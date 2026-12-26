use super::*;
use protocol::{Reply, Request};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

static PROCESS: Mutex<Option<Child>> = Mutex::new(None);
static PARTIAL: Mutex<String> = Mutex::new(String::new());
#[tauri::command]
pub fn progress() -> String {
    PARTIAL.lock().unwrap().clone()
}
#[tauri::command]
pub fn stop() {
    if let Some(c) = PROCESS.lock().unwrap().as_mut() {
        let _ = c.kill();
    }
}
type Pipes=(std::process::ChildStdin,BufReader<std::process::ChildStdout>);
static PIPES:Mutex<Option<Pipes>>=Mutex::new(None);
fn request(req:Request)->Result<(String,Option<u64>)>{
    let mut pipes=PIPES.lock().map_err(err)?;
    {
        let mut guard=PROCESS.lock().map_err(err)?;
        if guard.as_mut().is_some_and(|c|c.try_wait().ok().flatten().is_some()){
            guard.take();pipes.take();
        }
        if guard.is_none(){
            let mut c=Command::new(std::env::current_exe().map_err(err)?)
                .arg("--core").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(err)?;
            *pipes=Some((c.stdin.take().unwrap(),BufReader::new(c.stdout.take().unwrap())));
            *guard=Some(c);
        }
    }
    PARTIAL.lock().map_err(err)?.clear();
    let result=(||{
        let (input,output)=pipes.as_mut().unwrap();
        let mut bytes=serde_json::to_vec(&req).map_err(err)?;
        bytes.push(b'\n');
        input.write_all(&bytes).map_err(err)?;
        for line in output.lines(){
            match serde_json::from_str(&line.map_err(err)?).map_err(err)?{
                Reply::Ready if matches!(req,Request::Prepare{..})=>return Ok((String::new(),None)),
                Reply::Delta{text}=>PARTIAL.lock().map_err(err)?.push_str(&text),
                Reply::Answer{answer,tokens,..}=>return Ok((answer,tokens)),
                Reply::Error{message}=>return Err(message),
                _=>return Err("Неверный ответ ядра".into())
            }
        }
        Err("Запрос остановлен".into())
    })();
    if result.is_err(){
        pipes.take();
        if let Some(mut c)=PROCESS.lock().map_err(err)?.take(){let _=c.kill();let _=c.wait();}
    }
    PARTIAL.lock().map_err(err)?.clear();
    result
}
static BUSY:Mutex<()>=Mutex::new(());
pub fn ask(req:Request)->Result<(String,Option<u64>)>{
    let _busy=BUSY.try_lock().map_err(|_|"Уже выполняется запрос")?;
    request(req)
}
pub fn prepare(target:Target){
    if target.profile.codex{
        std::thread::spawn(move||{
            if let Ok(db)=Store::open(){
                if let Ok(instruction)=super::instruction(&db){
                    let _=request(Request::Prepare{target,instruction});
                }
            }
        });
    }
}

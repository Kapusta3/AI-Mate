use super::*;
use protocol::{Reply, Request};
use provider::TokenUsage;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

static PROCESS: Mutex<Option<Child>> = Mutex::new(None);
#[tauri::command]
pub fn stop() {
    tts::stop();
    if let Some(c) = PROCESS.lock().unwrap().as_mut() {
        let _ = c.kill();
    }
}
type Pipes=(std::process::ChildStdin,BufReader<std::process::ChildStdout>);
static PIPES:Mutex<Option<Pipes>>=Mutex::new(None);
fn request(req:Request, mut emit: impl FnMut(Reply))->Result<(String,TokenUsage,String)>{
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
    let result=(||{
        let (input,output)=pipes.as_mut().unwrap();
        let mut bytes=serde_json::to_vec(&req).map_err(err)?;
        bytes.push(b'\n');
        input.write_all(&bytes).map_err(err)?;
        for line in output.lines(){
            match serde_json::from_str(&line.map_err(err)?).map_err(err)?{
                Reply::Ready if matches!(req,Request::Prepare{..})=>return Ok((String::new(),TokenUsage::default(),String::new())),
                part @ (Reply::Delta{..} | Reply::Reasoning{..})=>emit(part),
                Reply::Answer{answer,usage,summary,..}=>return Ok((answer,usage,summary)),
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
    result
}
static BUSY:Mutex<()>=Mutex::new(());
pub fn ask(req:Request, deltas:tauri::ipc::Channel<Reply>, voice: Voice)->Result<(String,TokenUsage,Reasoning)>{
    let _busy=BUSY.try_lock().map_err(|_|"Уже выполняется запрос")?;
    let mut speech=tts::Speech::start(voice);
    let mut reasoning = Reasoning::default();
    let mut started = None;
    let result = request(req, |part| {
        match &part {
            Reply::Reasoning { text } => {
                started.get_or_insert_with(Instant::now);
                reasoning.text.push_str(text);
            }
            Reply::Delta { text } => {
                if reasoning.ms.is_none() {
                    reasoning.ms = started.map(|t| t.elapsed().as_millis() as u64);
                }
                if let Some(speech)=&mut speech {speech.push(text)}
            }
            _ => {}
        }
        let _ = deltas.send(part);
    });
    if let Some(speech)=speech {
        match &result {
            Ok((answer,_,_)) => speech.finish(answer),
            Err(_) => speech.cancel(),
        }
    }
    let (answer, usage, summary) = result?;
    if !summary.trim().is_empty() {
        reasoning.text = summary;
    }
    Ok((answer, usage, reasoning))
}
pub fn prepare(target:Target){
    if target.profile.codex{
        std::thread::spawn(move||{
            if let Ok(db)=Store::open(){
                if let Ok(mut instruction)=super::instruction(&db){
                    memory::prepare(&mut instruction, !general::read(&db).no_context, "", false);
                    let _=request(Request::Prepare{target,instruction}, |_| {});
                }
            }
        });
    }
}

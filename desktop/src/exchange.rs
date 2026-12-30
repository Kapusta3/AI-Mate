use super::*;
use protocol::{Reply, Request};
use provider::TokenUsage;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

static PROCESS: Mutex<Option<Child>> = Mutex::new(None);
#[tauri::command]
pub fn stop() {
    #[cfg(feature="assistant")]
    mate_assistant::cancel();
    tts::stop();
    if let Some(c) = PROCESS.lock().unwrap().as_mut() {
        let _ = c.kill();
    }
}
type Pipes = (
    std::process::ChildStdin,
    BufReader<std::process::ChildStdout>,
);
static PIPES: Mutex<Option<Pipes>> = Mutex::new(None);
fn request(
    req: Request,
    mut emit: impl FnMut(Reply) -> Option<ai_mate_core::tools::ToolOutput>,
) -> Result<(String, TokenUsage, String)> {
    let mut pipes = PIPES.lock().map_err(err)?;
    {
        let mut guard = PROCESS.lock().map_err(err)?;
        if guard
            .as_mut()
            .is_some_and(|c| c.try_wait().ok().flatten().is_some())
        {
            guard.take();
            pipes.take();
        }
        if guard.is_none() {
            let mut c = Command::new(std::env::current_exe().map_err(err)?)
                .arg("--core")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(err)?;
            *pipes = Some((
                c.stdin.take().unwrap(),
                BufReader::new(c.stdout.take().unwrap()),
            ));
            *guard = Some(c);
        }
    }
    let result = (|| {
        let (input, output) = pipes.as_mut().unwrap();
        let mut bytes = serde_json::to_vec(&req).map_err(err)?;
        bytes.push(b'\n');
        input.write_all(&bytes).map_err(err)?;
        for line in output.lines() {
            match serde_json::from_str(&line.map_err(err)?).map_err(err)? {
                Reply::Ready if matches!(req, Request::Prepare { .. }) => {
                    return Ok((String::new(), TokenUsage::default(), String::new()))
                }
                part @ (Reply::Generated { .. } | Reply::Delta { .. } | Reply::Reasoning { .. } | Reply::Activity { .. }) => {
                    emit(part);
                }
                part @ Reply::ToolCall { .. } => {
                    let response = emit(part).ok_or("Инструменты недоступны")?;
                    serde_json::to_writer(&mut *input, &response).map_err(err)?;
                    writeln!(input).and_then(|_| input.flush()).map_err(err)?;
                }
                Reply::Answer {
                    answer,
                    usage,
                    summary,
                    ..
                } => return Ok((answer, usage, summary)),
                Reply::Error { message } => return Err(message),
                _ => return Err("Неверный ответ ядра".into()),
            }
        }
        Err("Запрос остановлен".into())
    })();
    if result.is_err() {
        pipes.take();
        if let Some(mut c) = PROCESS.lock().map_err(err)?.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    result
}
static BUSY: Mutex<()> = Mutex::new(());
fn generated_photo(data: &str) -> Option<String> {
    use base64::{Engine,engine::general_purpose::STANDARD};
    use std::path::PathBuf;
    let path=std::path::Path::new(data);
    let bytes=if path.is_absolute() && !data.starts_with('/') {
        let home=std::env::var_os("CODEX_HOME").map(PathBuf::from)
            .or_else(||std::env::var_os("USERPROFILE").map(|p|PathBuf::from(p).join(".codex")))?;
        let root=home.join("generated_images").canonicalize().ok()?;
        let file=path.canonicalize().ok()?;
        if !file.starts_with(root) || file.metadata().ok()?.len()>20*1024*1024 {return None}
        std::fs::read(file).ok()?
    } else {
        if data.len()>28*1024*1024 {return None}
        STANDARD.decode(data.split_once(";base64,").map_or(data,|(_,v)|v)).ok()?
    };
    let mime=match image::guess_format(&bytes).ok()? {
        image::ImageFormat::Png=>"png",
        image::ImageFormat::Jpeg=>"jpeg",
        image::ImageFormat::WebP=>"webp",
        _=>return None,
    };
    Some(format!("data:image/{mime};base64,{}",STANDARD.encode(bytes)))
}

pub fn ask(
    req: Request,
    deltas: tauri::ipc::Channel<Reply>,
    voice: Voice,
    mode: catalog::ApprovalMode,
) -> Result<(String, TokenUsage, Reasoning, Vec<Activity>, Vec<String>)> {
    let mut generated=Vec::new();
    let mut missing=false;
    let _busy = BUSY.try_lock().map_err(|_| "Уже выполняется запрос")?;
    #[cfg(feature="assistant")]
    let dispatch = |reply| deltas.send(reply).map_err(err);
    #[cfg(feature="assistant")]
    let mut runtime = assistant_tools::runtime(&dispatch, &req, mode);
    #[cfg(not(feature="assistant"))]
    let _ = mode;
    let mut speech = tts::Speech::start(voice);
    let mut reasoning = Reasoning::default();
    let mut started = None;
    let result = request(req, |part| {
        match &part {
            #[cfg(feature="assistant")]
            Reply::ToolCall { name, arguments } => return Some(runtime.execute(name, arguments)),
            Reply::Generated { data } => {
                if let Some(photo)=generated_photo(data){generated.push(photo)}else{missing=true}
                return None;
            }
            #[cfg(feature="assistant")]
            Reply::Activity { text } => runtime.native(text),
            Reply::Reasoning { text } => {
                started.get_or_insert_with(Instant::now);
                reasoning.text.push_str(text);
            }
            Reply::Delta { text } => {
                if reasoning.ms.is_none() {
                    reasoning.ms = started.map(|t| t.elapsed().as_millis() as u64);
                }
                if let Some(speech) = &mut speech {
                    speech.push(text)
                }
            }
            _ => {}
        }
        let _ = deltas.send(part);
        None
    });
    #[cfg(feature="assistant")]
    let result=result.map(|(answer,usage,summary)|(runtime.checked_answer(&answer),usage,summary));
    if reasoning.ms.is_none(){reasoning.ms=started.map(|t|t.elapsed().as_millis() as u64)}
    if let Some(speech) = speech {
        match &result {
            Ok((answer, _, _)) => speech.finish(answer),
            Err(_) => speech.cancel(),
        }
    }
    let (answer, usage, summary) = result?;
    if !summary.trim().is_empty() {
        reasoning.text = summary;
    }
    let answer=if missing {format!("{answer}\n\nНе удалось получить изображение от Codex.")}else{answer};
    #[cfg(feature="assistant")]
    let actions = runtime.actions;
    #[cfg(not(feature="assistant"))]
    let actions = Vec::new();
    Ok((answer, usage, reasoning, actions, generated))
}
pub fn prepare(target: Target) {
    if target.profile.codex {
        std::thread::spawn(move || {
            if let Ok(db) = Store::open() {
                if let Ok(mut instruction) = super::instruction(&db) {
                    let mut settings = general::read(&db);
                    memory::prepare(&mut instruction, &mut settings, "", false);
                    let tools = assistant_tools::configure(
                        &settings,
                        true,
                        false,
                        &mut instruction,
                    );
                    let _ = request(
                        Request::Prepare {
                            target,
                            instruction,
                            tools,
                        },
                        |_| None,
                    );
                }
            }
        });
    }
}

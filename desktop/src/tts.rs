use super::{
    api::{speech::SpeechCommand, Voice},
    err, modules, shell, Result,
};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{mpsc, Mutex},
};

const UNAVAILABLE: &str = "Модуль озвучки недоступен. Проверьте mate-tts.exe рядом с приложением.";

fn command(arg: &str) -> Result<Command> {
    let path = modules::speech().ok_or(UNAVAILABLE)?;
    let mut cmd = Command::new(path);
    cmd.arg(arg).creation_flags(0x08000000);
    Ok(cmd)
}

pub fn control(op: &str) -> Result<serde_json::Value> {
    static INSTALL: Mutex<()> = Mutex::new(());
    let _guard = if op == "--install" {
        Some(INSTALL.try_lock().map_err(|_| "Загрузка уже идёт")?)
    } else {
        None
    };
    // Serialize process creation with shutdown, never the download or file dialog.
    let child = {
        let session = SESSION.lock().map_err(err)?;
        if session.closing {
            return Err(UNAVAILABLE.into());
        }
        command(op)?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(err)?
    };
    let output = child.wait_with_output().map_err(err)?;
    if !output.status.success() {
        return Err(UNAVAILABLE.into());
    }
    serde_json::from_slice::<Result<_>>(&output.stdout).map_err(err)?
}

pub fn installed() -> bool {
    control("--installed")
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

// Only the pipe thread may block on a busy engine. Chat streaming stays independent.
fn spawn() -> Result<Worker> {
    let mut child = command("--serve")?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let worker_id = child.id();
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel::<SpeechCommand>();
    std::thread::spawn(move || {
        for cmd in rx {
            if serde_json::to_writer(&mut input, &cmd).is_err() || input.write_all(b"\n").is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for line in BufReader::new(output)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if let Ok(message) = serde_json::from_str::<String>(&line) {
                shell::report(message);
            }
        }
        let _ = child.wait();
        // Clear only the dead worker: a replacement may already be active.
        if let Ok(mut session) = SESSION.lock() {
            if session
                .tx
                .as_ref()
                .is_some_and(|worker| worker.id == worker_id)
            {
                session.tx = None;
            }
        }
    });
    Ok(Worker { id: worker_id, tx })
}

struct Worker {
    id: u32,
    tx: mpsc::Sender<SpeechCommand>,
}
struct Session {
    closing: bool,
    generation: u64,
    tx: Option<Worker>,
}
static SESSION: Mutex<Session> = Mutex::new(Session {
    closing: false,
    generation: 0,
    tx: None,
});

fn begin(cmd: SpeechCommand, launch: bool) -> Result<u64> {
    let mut session = SESSION.lock().map_err(err)?;
    if session.closing {
        return Err(UNAVAILABLE.into());
    }
    session.generation += 1;
    let cmd = if let Some(Worker { tx, .. }) = &session.tx {
        match tx.send(cmd) {
            Ok(()) => return Ok(session.generation),
            Err(error) => error.0,
        }
    } else {
        cmd
    };
    session.tx = None;
    if launch {
        let worker = spawn()?;
        worker.tx.send(cmd).map_err(err)?;
        session.tx = Some(worker);
    }
    Ok(session.generation)
}

pub fn stop() {
    let _ = begin(SpeechCommand::Cancel, false);
}

pub fn shutdown() {
    if let Ok(mut session) = SESSION.lock() {
        session.closing = true;
        session.tx = None;
    }
}

pub fn configure(v: &Voice) {
    if let Err(error) = begin(SpeechCommand::Configure(v.clone()), v.enabled) {
        shell::report(error);
    }
}

pub struct Speech(u64);
impl Speech {
    pub fn start(voice: Voice) -> Option<Self> {
        if !voice.enabled {
            return None;
        }
        let speaker = if voice.lips {
            crate::workspace::speaker()
        } else {
            None
        };
        begin(SpeechCommand::Start(voice, speaker), true)
            .ok()
            .map(Self)
    }

    fn send(&self, cmd: SpeechCommand) {
        if let Ok(session) = SESSION.lock() {
            if self.0 == session.generation {
                if let Some(Worker { tx, .. }) = &session.tx {
                    let _ = tx.send(cmd);
                }
            }
        }
    }
    pub fn push(&mut self, delta: &str) {
        self.send(SpeechCommand::Push(delta.into()));
    }
    pub fn finish(self, answer: &str) {
        self.send(SpeechCommand::Finish(answer.into()));
    }
    pub fn cancel(self) {
        self.send(SpeechCommand::Cancel);
    }
}

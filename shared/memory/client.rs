//! Persistent local worker. One request at a time, no replay after communication errors.
use super::{Request, PROTOCOL};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
const LOST: &str = "Связь с памятью прервана. Обновите данные перед повтором.";

type Exchange = (Request, mpsc::Sender<Result<Value>>);

struct Worker {
    process: Child,
    tx: mpsc::Sender<Exchange>,
}

impl Worker {
    fn start(command: &mut Command) -> Result<Self> {
        let mut process = command
            .arg(PROTOCOL)
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(err)?;
        let mut input = process.stdin.take().unwrap();
        let mut output = BufReader::new(process.stdout.take().unwrap());
        let (tx, rx) = mpsc::channel::<Exchange>();
        // Keep blocking pipe operations off the thread that enforces the deadline.
        std::thread::spawn(move || {
            for (request, reply) in rx {
                let Ok(mut line) = serde_json::to_vec(&request) else {
                    break;
                };
                line.push(b'\n');
                if input.write_all(&line).is_err() {
                    break;
                }
                line.clear();
                if !matches!(output.read_until(b'\n', &mut line), Ok(n) if n > 0) {
                    break;
                }
                let Ok(result) = serde_json::from_slice(&line) else {
                    break;
                };
                if reply.send(result).is_err() {
                    break;
                }
            }
        });
        Ok(Self { process, tx })
    }
}

#[derive(Default)]
pub struct Service {
    worker: Option<Worker>,
    closing: bool,
}

impl Service {
    pub const fn new() -> Self {
        Self {
            worker: None,
            closing: false,
        }
    }
    pub fn shutdown(&mut self) {
        self.closing = true;
        self.worker = None;
    }

    pub fn ask(&mut self, command: &mut Command, req: Request) -> Result<Value> {
        if self.closing {
            return Err(LOST.into());
        }
        if self
            .worker
            .as_mut()
            .is_some_and(|w| !matches!(w.process.try_wait(), Ok(None)))
        {
            self.worker = None;
        }
        if self.worker.is_none() {
            self.worker = Some(Worker::start(command)?);
        }
        let worker = self.worker.as_mut().unwrap();
        let (tx, rx) = mpsc::channel();
        let timeout = match &req {
            Request::Edit { .. } => Duration::from_secs(30),
            _ => Duration::from_secs(6),
        };
        if worker.tx.send((req, tx)).is_ok() {
            if let Ok(result) = rx.recv_timeout(timeout) {
                return result;
            }
        }
        // Never replay an interrupted write: the worker may already have committed it.
        let _ = worker.process.kill();
        let _ = worker.process.wait();
        self.worker = None;
        Err(LOST.into())
    }
}

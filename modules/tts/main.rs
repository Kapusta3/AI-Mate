mod player;
mod supertonic;
pub use supertonic::{custom_files, import_voice, voice_dir};
mod text;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, LazyLock,
    },
    thread,
    time::Duration,
};
use text::Phrases;

use anyhow::Result;
use mate_contracts::{
    speech::{Speaker, SpeechCommand},
    Voice,
};

struct Audio {
    rate: u32,
    samples: Vec<f32>,
}

trait Engine {
    fn synthesize(
        &mut self,
        text: &str,
        voice: &Voice,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Audio>;
}

fn load(id: &str) -> Result<Box<dyn Engine>> {
    match id {
        "supertonic-3" => Ok(Box::new(supertonic::Supertonic::load()?)),
        _ => anyhow::bail!("Неизвестный движок озвучки: {id}"),
    }
}

static GENERATION: AtomicU64 = AtomicU64::new(0);
type Loaded = Option<(String, Box<dyn Engine>)>;

static WORKER: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<Job>();
    thread::spawn(move || {
        let mut engine: Loaded = None;
        for job in rx {
            if !current(job.id) {
                continue;
            }
            // A broken backend must not take down chat or poison future requests.
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job.run(&mut engine)));
            match result {
                Ok(Ok(())) => {}
                Ok(Err(e)) => fail(job.id, e),
                Err(_) => {
                    engine = None;
                    fail(job.id, anyhow::anyhow!("Сбой синтеза"));
                }
            }
        }
    });
    tx
});

struct Job {
    id: u64,
    voice: Option<Voice>,
    lines: Option<mpsc::Receiver<String>>,
    speaker: Option<Speaker>,
}
impl Job {
    fn run(&self, cache: &mut Loaded) -> Result<()> {
        let Some(v) = &self.voice else {
            *cache = None;
            return Ok(());
        };
        if cache.as_ref().is_none_or(|(id, _)| id != &v.engine) {
            *cache = Some((v.engine.clone(), load(&v.engine)?));
        }
        let Some(lines) = &self.lines else {
            return Ok(());
        }; // Preload only.
        let engine = cache.as_mut().unwrap().1.as_mut();
        let id = self.id;
        let (tx, rx) = mpsc::sync_channel(1);
        let voice = v.clone();
        let speaker = self.speaker.clone();
        thread::spawn(move || {
            if let Err(e) = player::play(rx, &voice, id, speaker) {
                fail(id, e)
            }
        });
        // Only this thread can block on playback. Never stall the LLM reader.
        while current(id) {
            match lines.recv_timeout(Duration::from_millis(40)) {
                Ok(line) => {
                    let audio = engine.synthesize(&line, v, &|| !current(id))?;
                    if !current(id) || tx.send(audio).is_err() {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
        Ok(())
    }
}
fn current(id: u64) -> bool {
    GENERATION.load(Ordering::Acquire) == id
}
fn fail(id: u64, error: anyhow::Error) {
    if GENERATION
        .compare_exchange(id, id + 1, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        println!("{}", serde_json::json!(format!("Озвучка · {error:#}")));
    }
}
pub fn stop() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

pub fn configure(v: &Voice) {
    let id = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    if v.enabled || LazyLock::get(&WORKER).is_some() {
        let _ = WORKER.send(Job {
            id,
            voice: v.enabled.then(|| v.clone()),
            lines: None,
            speaker: None,
        });
    }
}

pub struct Speech {
    id: u64,
    tx: mpsc::Sender<String>,
    phrases: Phrases,
    streamed: bool,
}
impl Speech {
    pub fn start(v: Voice, speaker: Option<Speaker>) -> Option<Self> {
        let id = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
        if !v.enabled {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        WORKER
            .send(Job {
                id,
                voice: Some(v),
                lines: Some(rx),
                speaker,
            })
            .ok()?;
        Some(Self {
            id,
            tx,
            phrases: Phrases::default(),
            streamed: false,
        })
    }

    pub fn push(&mut self, delta: &str) {
        if current(self.id) {
            self.streamed |= !delta.is_empty();
            self.phrases.push(delta, |s| {
                let _ = self.tx.send(s);
            });
        }
    }

    pub fn finish(mut self, answer: &str) {
        if !self.streamed {
            self.push(answer)
        }
        if current(self.id) {
            self.phrases.finish(|s| {
                let _ = self.tx.send(s);
            });
        }
    }
}

pub fn install() -> Result<bool> {
    supertonic::install()?;
    Ok(true)
}
pub fn installed() -> bool {
    supertonic::installed()
}

#[test]
#[ignore = "Requires installed Supertonic 3"]
fn russian_audio() -> Result<()> {
    let v = Voice::default();
    // Simulate switching TTS off and back on in the same process.
    drop(load(&v.engine)?);
    let mut engine = load(&v.engine)?;
    for line in [
        "Привет!",
        "Я рада тебя видеть. Как прошёл твой день?",
        "Наконец-то мы можем поговорить.",
    ] {
        let start = std::time::Instant::now();
        let audio = engine.synthesize(line, &v, &|| false)?;
        eprintln!(
            "{line} · {:?} · {} samples",
            start.elapsed(),
            audio.samples.len()
        );
        assert!(audio.samples.len() > audio.rate as usize / 4);
        assert!(audio.samples.iter().all(|x| x.is_finite()));
        assert!(audio.samples.iter().any(|x| x.abs() > 0.02));
    }
    Ok(())
}

#[test]
fn streamed_and_whole_answers_are_read_once() {
    fn collect(parts: &[&str], full: &str) -> Vec<String> {
        let (tx, rx) = mpsc::channel();
        let mut speech = Speech {
            id: GENERATION.load(Ordering::Acquire),
            tx,
            phrases: Phrases::default(),
            streamed: false,
        };
        for part in parts {
            speech.push(part)
        }
        speech.finish(full);
        rx.into_iter().collect()
    }
    let full = "Привет! Как дела";
    assert_eq!(
        collect(&["При", "вет! Как де", "ла"], full),
        ["Привет!", "Как дела"]
    );
    assert_eq!(collect(&[], full), ["Привет!", "Как дела"]);
    assert!(collect(&["```rust\nкод\n```"], "код").is_empty());
}

#[test]
#[ignore = "Downloads or verifies the pinned model and ONNX Runtime"]
fn install_voice() {
    assert!(install().unwrap());
}

mod worker;
fn main() -> Result<()> {
    let op = std::env::args().nth(1).unwrap_or_default();
    if op == "--serve" {
        return worker::serve();
    }
    let result = worker::control(&op).map_err(|e| format!("{e:#}"));
    println!("{}", serde_json::to_string(&result)?);
    Ok(())
}

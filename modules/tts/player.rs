use super::{current, Audio, Voice};
use anyhow::Result;
use rodio::{buffer::SamplesBuffer, OutputStreamBuilder, Sink, Source};
use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{Receiver, TryRecvError},
        Arc,
    },
    time::Duration,
};

const FRAME: Duration = Duration::from_millis(20);

fn envelope(audio: &Audio) -> Vec<f32> {
    let mut level = 0f32;
    audio
        .samples
        .chunks((audio.rate / 50) as usize)
        .map(|samples| {
            let rms = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt();
            let target = ((rms - 0.007) * 6.0).clamp(0., 0.88);
            level += (target - level) * if target > level { 0.78 } else { 0.36 };
            if level < 0.025 {
                0.
            } else {
                level
            }
        })
        .collect()
}

// The mixer consumes these envelopes with the audio. Never do IPC on the audio thread.
fn append(sink: &Sink, audio: Audio, id: u64, level: Arc<AtomicU32>, lips: bool) {
    let mut frames = if lips { envelope(&audio) } else { Vec::new() }.into_iter();
    let source = SamplesBuffer::new(1, audio.rate, audio.samples)
        .stoppable()
        .periodic_access(FRAME, move |source| {
            if !current(id) {
                source.stop()
            }
            level.store(
                frames.next().unwrap_or_default().to_bits(),
                Ordering::Relaxed,
            );
        });
    sink.append(source);
}

pub(super) fn play(
    rx: Receiver<Audio>,
    voice: &Voice,
    id: u64,
    speaker: Option<super::Speaker>,
) -> Result<()> {
    let Ok(first) = rx.recv() else { return Ok(()) };
    if !current(id) {
        return Ok(());
    }
    let mut stream = OutputStreamBuilder::open_default_stream()?;
    stream.log_on_drop(false);
    let sink = Sink::connect_new(stream.mixer());
    sink.set_volume(voice.volume.min(100) as f32 / 100.);
    let level = Arc::new(AtomicU32::new(0));
    append(&sink, first, id, level.clone(), voice.lips);
    let mut mouth = if voice.lips {
        speaker.and_then(|s| mate_avatar::Mouth::connect(s.session, &s.actor))
    } else {
        None
    };
    let mut silent = false;
    while current(id) {
        if sink.len() < 2 {
            match rx.try_recv() {
                Ok(audio) => append(&sink, audio, id, level.clone(), voice.lips),
                Err(TryRecvError::Disconnected) if sink.empty() => break,
                Err(_) => {}
            }
        }
        if let Some(connection) = &mut mouth {
            let value = if sink.empty() {
                0.
            } else {
                f32::from_bits(level.load(Ordering::Relaxed))
            };
            if !silent || value > 0. {
                if connection.level(value).is_err() {
                    mouth = None;
                } else {
                    #[cfg(test)]
                    if value > 0.05 {
                        SENT.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            silent = value == 0.;
        }
        std::thread::sleep(FRAME);
    }
    sink.stop();
    if let Some(mut connection) = mouth {
        let _ = connection.level(0.);
    }
    Ok(())
}

#[cfg(test)]
static SENT: AtomicU32 = AtomicU32::new(0);

#[test]
#[ignore = "Requires installed Supertonic 3, an audio device and a running VRM overlay"]
fn live_speech() {
    use super::{stop, Speech};
    use std::{thread::sleep, time::Instant};
    let scene = mate_avatar::poll(None, false).unwrap();
    assert!(scene.visible);
    for pass in 1..=2 {
        SENT.store(0, Ordering::Relaxed);
        let started = Instant::now();
        let mut speech = Speech::start(
            Voice {
                enabled: true,
                volume: 0,
                ..Default::default()
            },
            Some(super::Speaker {
                session: scene.session,
                actor: scene.id.clone(),
            }),
        )
        .unwrap();
        speech.push("При");
        speech.push("вет!");
        while SENT.load(Ordering::Relaxed) == 0 {
            assert!(
                started.elapsed() < Duration::from_secs(12),
                "Нет кадров синхронизации"
            );
            sleep(Duration::from_millis(5));
        }
        eprintln!(
            "Pass {pass}, first mouth frame acknowledged in {:?}",
            started.elapsed()
        );
        speech.push(" Ещё одна фраза.");
        stop();
        speech.finish("Привет! Ещё одна фраза.");
        sleep(Duration::from_millis(200));
        let count = SENT.load(Ordering::Relaxed);
        sleep(Duration::from_millis(350));
        assert_eq!(count, SENT.load(Ordering::Relaxed));
    }
}

#[test]
fn mouth_follows_audio_and_closes_in_silence() {
    let mut samples = vec![0.; 100];
    samples.extend([0.2; 100]);
    samples.extend([0.; 300]);
    let levels = envelope(&Audio {
        samples,
        rate: 1000,
    });
    assert_eq!(levels[0], 0.);
    assert!(levels[6] > 0.75);
    assert_eq!(levels.last(), Some(&0.));
}

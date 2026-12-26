use crate::{render::Draw, runtime, windows};
use anyhow::{Context, Result, ensure};
use rodio::{
    Decoder, OutputStream, OutputStreamHandle, Sink, Source, source::UniformSourceIterator,
};
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

type Gains = Arc<Mutex<[f32; 2]>>;
struct Voice {
    sink: Sink,
    target: Gains,
    volume: f32,
}
#[derive(Default)]
pub struct Speakers {
    voices: HashMap<String, Voice>,
    output: Option<(OutputStream, OutputStreamHandle)>,
}

// Coordinates in half-screen units relative to the primary display.
fn gains(x: f32, y: f32, volume: f32) -> [f32; 2] {
    let pan = (0.8 * x).tanh();
    let distance = (x.abs() - 1.).max(0.).hypot((y.abs() - 1.).max(0.));
    let level = volume / (1. + 0.25 * distance);
    [
        level * ((1. - pan) * 0.5).sqrt(),
        level * ((1. + pan) * 0.5).sqrt(),
    ]
}

impl Speakers {
    pub fn stop(&mut self, id: &str) {
        self.voices.remove(id);
    }
    pub fn play(&mut self, root: &Path, id: &str, file: &str, volume: f32) -> Result<()> {
        ensure!((0.0..=1.0).contains(&volume), "volume must be 0..1");
        let root = root.canonicalize()?;
        let dir = root.join("assets/audio").canonicalize()?;
        let path = dir.join(file).canonicalize()?;
        ensure!(
            dir.starts_with(root) && path.starts_with(dir) && path.is_file(),
            "Expected file in assets/audio"
        );
        let decoder = Decoder::new(BufReader::new(File::open(path)?))?;
        let rate = decoder.sample_rate();
        let stereo = UniformSourceIterator::<_, f32>::new(decoder, 2, rate);
        if self.output.is_none() {
            self.output = Some(OutputStream::try_default().context("Audio output")?);
        }
        let sink = Sink::try_new(&self.output.as_ref().unwrap().1)?;
        sink.pause();
        let target = Gains::default();
        sink.append(Positioned {
            stereo,
            target: target.clone(),
            current: [0.; 2],
            right: None,
            rate,
        });
        self.voices.insert(
            id.to_owned(),
            Voice {
                sink,
                target,
                volume,
            },
        );
        Ok(())
    }
    pub fn update(&mut self, hwnd: isize, draws: &[Draw], pv: glam::Mat4, size: [f32; 2]) {
        if self.voices.is_empty() {
            self.output = None;
            return;
        }
        let rect = windows::bounds(hwnd);
        let (w, h) = unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN).max(1) as f32,
                GetSystemMetrics(SM_CYSCREEN).max(1) as f32,
            )
        };
        self.voices.retain(|id, v| {
            let Some(d) = draws.iter().find(|d| &d.id == id) else {
                return false;
            };
            if v.sink.empty() {
                return false;
            }
            let [x, y] = runtime::landmark(d, "head", pv, size).unwrap_or_else(|| {
                let p = pv * d.model * glam::Vec4::W;
                if p.w <= 0. {
                    return [size[0] / 2., size[1] / 2.];
                }
                [
                    (1. + p.x / p.w) * size[0] / 2.,
                    (1. - p.y / p.w) * size[1] / 2.,
                ]
            });
            *v.target.lock().unwrap() = gains(
                2. * (rect.left as f32 + x) / w - 1.,
                2. * (rect.top as f32 + y) / h - 1.,
                v.volume,
            );
            if v.sink.is_paused() {
                v.sink.play();
            }
            true
        });
    }
}

struct Positioned<S> {
    stereo: S,
    target: Gains,
    current: [f32; 2],
    right: Option<f32>,
    rate: u32,
}
impl<S: Iterator<Item = f32>> Iterator for Positioned<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(r) = self.right.take() {
            return Some(r);
        }
        let mono = (self.stereo.next()? + self.stereo.next()?) * 0.5;
        // Smooth changes over roughly 10 ms without blocking the audio thread.
        if let Ok(target) = self.target.try_lock() {
            for i in 0..2 {
                self.current[i] +=
                    (target[i] - self.current[i]) * (100. / self.rate as f32).min(1.);
            }
        }
        self.right = Some(mono * self.current[1]);
        Some(mono * self.current[0])
    }
}
impl<S: Iterator<Item = f32>> Source for Positioned<S> {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[test]
fn desktop_pan() {
    let center = gains(0., 0., 1.);
    assert_eq!(center[0], center[1]);
    let edge = gains(1., 0., 1.);
    let side = gains(2., 0., 1.);
    assert!(side[1] / side[0] > edge[1] / edge[0] && edge[1] > edge[0]);
    assert_eq!(gains(-2., 0., 1.), [side[1], side[0]]);
    assert!(side[1] < edge[1]);
}

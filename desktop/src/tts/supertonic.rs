use super::{Audio, Engine, Voice};
use anyhow::{ensure, Context, Result};
use ort::{environment::Environment, session::Session, value::Tensor};
use rand_distr::{Distribution, StandardNormal};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use unicode_normalization::UnicodeNormalization;

const DLL: &str = "onnxruntime-win-x64-1.23.2/lib/onnxruntime.dll";
const DLL_HASH: &str = "DEC964AB1EE36CC9B0AE247D13B376627992FC57DEC0454354017AB8FD84F1EA";
const FILES: &str = include_str!("files.sha256");

fn directory() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Нет LOCALAPPDATA")?)
            .join("AI Mate/tts/supertonic-3"),
    )
}

pub fn installed() -> bool {
    let Ok(voices) = voice_dir() else {
        return false;
    };
    directory().is_ok_and(|dir| {
        dir.join(DLL).is_file()
            && FILES.lines().all(|line| {
                line.split_once(' ').is_some_and(|(_, path)| {
                    match path.strip_prefix("voice_styles/") {
                        Some(name) => voices.join(name).is_file(),
                        None => dir.join(path).is_file(),
                    }
                })
            })
    })
}

pub fn install() -> Result<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Загрузка уже идёт"))?;
    let ps = PathBuf::from(std::env::var_os("SystemRoot").context("Нет SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let output = Command::new(ps)
        .creation_flags(0x08000000)
        .env_remove("PSModulePath")
        .env("MATE_ORT_HASH", DLL_HASH)
        .env("MATE_VOICE_FILES", FILES)
        .env("MATE_VOICES", voice_dir()?)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("install.ps1"),
        ])
        .output()?;
    ensure!(
        output.status.success() && installed(),
        "Ошибка загрузки Supertonic 3 · {}",
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .next()
            .unwrap_or("проверьте соединение")
    );
    Ok(())
}

#[derive(Deserialize)]
struct Component {
    data: Vec<Vec<Vec<f32>>>,
    dims: [usize; 3],
}

impl Component {
    fn tensor(self) -> Result<Tensor<f32>> {
        Ok(Tensor::from_array((
            self.dims,
            self.data
                .into_iter()
                .flatten()
                .flatten()
                .collect::<Vec<_>>(),
        ))?)
    }
}

#[derive(Deserialize)]
struct Style {
    style_dp: Component,
    style_ttl: Component,
}

fn builtin(name: &str) -> bool {
    Voice::SPEAKERS
        .iter()
        .any(|id| name.eq_ignore_ascii_case(&format!("{id}.json")))
}

fn project_root() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let parent = exe.parent().context("Нет папки приложения")?;
    // Cargo may use a target directory outside the checkout.
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    if cfg!(debug_assertions) && parent.ends_with("target/debug") && manifest.is_dir() {
        return Ok(manifest.parent().unwrap().to_owned());
    }
    let root = parent
        .ancestors()
        .nth(3)
        .filter(|root| parent.starts_with(root.join("desktop/target")))
        .unwrap_or(parent);
    Ok(root.to_owned())
}

pub fn voice_dir() -> Result<PathBuf> {
    let root = if cfg!(test) {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_owned()
    } else {
        project_root()?
    };
    let dir = root.join("voices");
    fs::create_dir_all(&dir)?;
    let marker = dir.join(".migrated");
    if !marker.exists() {
        let legacy = directory()?;
        for folder in ["voice_styles", "custom_voices"] {
            let source = legacy.join(folder);
            if !source.is_dir() {
                continue;
            }
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if !entry.file_type()?.is_file() || !name.to_ascii_lowercase().ends_with(".json") {
                    continue;
                }
                let dest = if folder == "custom_voices" && builtin(&name) {
                    dir.join(format!("{} (custom).json", &name[..2]))
                } else {
                    dir.join(name)
                };
                if !dest.exists() {
                    let pending = dir.join(format!("{}.part", uuid::Uuid::new_v4()));
                    fs::copy(entry.path(), &pending)?;
                    if let Err(error) = fs::hard_link(&pending, &dest) {
                        if !dest.exists() {
                            fs::rename(&pending, &dest).with_context(|| error.to_string())?;
                            continue;
                        }
                    }
                    fs::remove_file(pending)?;
                }
            }
        }
        fs::write(marker, b"")?;
    }
    Ok(dir)
}

pub fn custom_files() -> Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(voice_dir()?)?.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            if let Ok(name) = entry.file_name().into_string() {
                if name.len() > 5 && name.to_ascii_lowercase().ends_with(".json") && !builtin(&name)
                {
                    files.push(name)
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

fn custom_style(path: &Path) -> Result<(Style, Vec<u8>)> {
    ensure!(
        fs::metadata(path)?.len() <= 4 * 1024 * 1024,
        "Файл голоса превышает 4 МБ"
    );
    let bytes = fs::read(path)?;
    let style: Style =
        serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
            .context("Ожидается JSON голоса Supertonic 3")?;
    for (part, rows, cols) in [(&style.style_dp, 8, 16), (&style.style_ttl, 50, 256)] {
        ensure!(
            part.dims == [1, rows, cols]
                && part.data.len() == 1
                && part.data[0].len() == rows
                && part.data[0]
                    .iter()
                    .all(|row| row.len() == cols && row.iter().all(|x| x.is_finite())),
            "Несовместимый формат голоса Supertonic 3"
        );
    }
    Ok((style, bytes))
}

pub fn import_voice() -> Result<Option<String>> {
    use std::io::Write;
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Supertonic 3", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let (_, bytes) = custom_style(&path)?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Недопустимое имя")?;
    ensure!(
        name.len() > 5 && name.to_ascii_lowercase().ends_with(".json"),
        "Выберите JSON"
    );
    ensure!(!builtin(name), "Имя встроенного голоса. Переименуйте файл.");
    let dest = voice_dir()?.join(name);
    if dest.exists() {
        ensure!(
            path.canonicalize()? == dest.canonicalize()?,
            "Такое имя уже занято. Переименуйте файл."
        );
    } else {
        fs::File::create_new(dest)?.write_all(&bytes)?;
    }
    Ok(Some(name.into()))
}

fn json<T: serde::de::DeserializeOwned>(dir: &Path, file: &str) -> Result<T> {
    Ok(serde_json::from_slice(
        &fs::read(dir.join(file)).with_context(|| file.to_owned())?,
    )?)
}

pub struct Supertonic {
    duration: Session,
    encoder: Session,
    estimator: Session,
    vocoder: Session,
    index: Vec<i64>,
    style: Option<(String, Tensor<f32>, Tensor<f32>)>,
}

// ORT permits only one environment per process, even after the last session
// is dropped. Keep it alive while the voice toggle releases the model weights.
fn environment(dir: &Path) -> Result<Environment> {
    static ENV: std::sync::Mutex<Option<Environment>> = std::sync::Mutex::new(None);
    let mut slot = ENV.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(env) = slot.as_ref() {
        return Ok(env.clone());
    }
    let dll = dir.join(DLL);
    ensure!(
        format!("{:X}", Sha256::digest(fs::read(&dll)?)) == DLL_HASH,
        "Повреждён ONNX Runtime"
    );
    let env = ort::init_from(dll)?.with_telemetry(false).build()?;
    *slot = Some(env.clone());
    Ok(env)
}

impl Supertonic {
    pub fn load() -> Result<Self> {
        ensure!(
            installed(),
            "Скачайте Supertonic 3 в разделе «Голос и озвучка»"
        );
        let dir = directory()?;
        let env = environment(&dir)?;
        let load = |name: &str| -> Result<Session> {
            Ok(Session::builder(&env)?
                .with_config_entry("session.intra_op.allow_spinning", "0")
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .with_intra_threads(4)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .commit_from_file(dir.join("onnx").join(name))?)
        };
        Ok(Self {
            duration: load("duration_predictor.onnx")?,
            encoder: load("text_encoder.onnx")?,
            estimator: load("vector_estimator.onnx")?,
            vocoder: load("vocoder.onnx")?,
            index: json(&dir, "onnx/unicode_indexer.json")?,
            style: None,
        })
    }
}

impl Engine for Supertonic {
    fn synthesize(
        &mut self,
        text: &str,
        settings: &Voice,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Audio> {
        let voice = &settings.speaker;
        if let Some(name) = voice.strip_prefix("custom:") {
            let migrated;
            let name = if builtin(name) {
                migrated = format!("{} (custom).json", &name[..2]);
                &migrated
            } else {
                name
            };
            ensure!(
                custom_files()?.iter().any(|file| file == name),
                "Голос не найден. Выберите другой голос."
            );
            let (s, _) = custom_style(&voice_dir()?.join(name))?;
            self.style = Some((voice.clone(), s.style_dp.tensor()?, s.style_ttl.tensor()?));
        } else if !self.style.as_ref().is_some_and(|s| &s.0 == voice) {
            ensure!(
                Voice::SPEAKERS.contains(&voice.as_str()),
                "Неизвестный голос"
            );
            let s: Style = json(&voice_dir()?, &format!("{voice}.json"))?;
            self.style = Some((voice.clone(), s.style_dp.tensor()?, s.style_ttl.tensor()?));
        }
        let (_, dp, ttl) = self.style.as_ref().unwrap();
        let lang = if text.chars().any(|c| matches!(c, 'А'..='я' | 'Ё' | 'ё')) {
            "ru"
        } else {
            "en"
        };
        let mut text = text
            .replace(['—', '–'], "-")
            .replace(['«', '»', '“', '”'], "\"")
            .replace(['<', '>'], " ");
        if !text.ends_with(['.', '!', '?', ',', ':', ';', '"', '…']) {
            text.push('.');
        }
        let ids: Vec<i64> = format!("<{lang}>{text}</{lang}>")
            .nfkd()
            .filter_map(|c| self.index.get(c as usize).copied().filter(|&id| id >= 0))
            .collect();
        let n = ids.len();
        let ids = Tensor::from_array(([1, n], ids))?;
        let mask = Tensor::from_array(([1, 1, n], vec![1f32; n]))?;
        let predicted = self
            .duration
            .run(ort::inputs!["text_ids"=>&ids,"text_mask"=>&mask,"style_dp"=>dp])?;
        let duration = predicted["duration"].try_extract_tensor::<f32>()?.1[0] * 100.
            / settings.speed.clamp(70, 140) as f32;
        ensure!(
            duration.is_finite() && duration > 0. && duration < 60.,
            "Неверная длительность фразы"
        );
        let encoded = self
            .encoder
            .run(ort::inputs!["text_ids"=>&ids,"text_mask"=>&mask,"style_ttl"=>ttl])?;

        // Single unpadded utterance. Dimensions fixed by the pinned v3 onnx/tts.json.
        const RATE: u32 = 44100;
        const STEPS: usize = 5;
        let samples = (duration * RATE as f32) as usize;
        let frames = samples.div_ceil(512 * 6);
        let channels = 24 * 6;
        let noise: Vec<f32> = StandardNormal
            .sample_iter(rand::rng())
            .take(frames * channels)
            .collect();
        let mut latent = Tensor::from_array(([1, channels, frames], noise))?.into_dyn();
        let latent_mask = Tensor::from_array(([1, 1, frames], vec![1f32; frames]))?;
        let total = Tensor::from_array(([1], vec![STEPS as f32]))?;
        for step in 0..STEPS {
            ensure!(!cancelled(), "Остановлено");
            let current = Tensor::from_array(([1], vec![step as f32]))?;
            latent = self
                .estimator
                .run(ort::inputs![
                    "noisy_latent"=>&latent,"latent_mask"=>&latent_mask,
                    "text_emb"=>&encoded["text_emb"],"text_mask"=>&mask,"style_ttl"=>ttl,
                    "current_step"=>&current,"total_step"=>&total
                ])?
                .remove("denoised_latent")
                .context("Нет denoised_latent")?;
        }
        ensure!(!cancelled(), "Остановлено");
        let output = self.vocoder.run(ort::inputs!["latent"=>&latent])?;
        let pcm = output["wav_tts"].try_extract_tensor::<f32>()?.1;
        ensure!(pcm.len() >= samples && samples > 0, "Пустой звук");
        // Preserve soft onsets and sentence pauses but discard extra padding.
        let pcm = &pcm[..samples];
        let first = pcm
            .iter()
            .position(|v| v.abs() > 0.004)
            .context("Синтез вернул тишину")?;
        let last = pcm.iter().rposition(|v| v.abs() > 0.004).unwrap();
        let start = first.saturating_sub(RATE as usize / 25);
        let end = (last + RATE as usize / 5).min(samples);
        #[cfg(test)]
        eprintln!(
            "Trimmed {} ms leading, {} ms trailing silence",
            start * 1000 / RATE as usize,
            (samples - end) * 1000 / RATE as usize
        );
        Ok(Audio {
            rate: RATE,
            samples: pcm[start..end].to_vec(),
        })
    }
}

#[test]
fn shared_voice_styles_are_valid() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voices");
    for name in ["mita.json", "sleepy_mita.json", "P12.json"] {
        custom_style(&dir.join(name)).with_context(|| name)?;
    }
    Ok(())
}

#[test]
#[ignore = "Requires installed Supertonic 3"]
fn custom_voice_audio() -> Result<()> {
    let name = format!("Проверка-{}.json", uuid::Uuid::new_v4());
    let path = voice_dir()?.join(&name);
    fs::copy(voice_dir()?.join("F1.json"), &path)?;
    let result = (|| -> Result<()> {
        let mut engine = Supertonic::load()?;
        let voice = Voice {
            speaker: format!("custom:{name}"),
            ..Default::default()
        };
        let audio = engine.synthesize("Привет!", &voice, &|| false)?;
        ensure!(audio.samples.iter().any(|x| x.abs() > 0.02));
        Ok(())
    })();
    fs::remove_file(path)?;
    result
}

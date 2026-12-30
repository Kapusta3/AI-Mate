use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{fs, path::Path};

const LIMIT: u64 = 20 * 1024 * 1024;
fn mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("jpeg"),
        "png" => Some("png"),
        "webp" => Some("webp"),
        _ => None,
    }
}

fn library(dir: &Path, op: &str, name: &str, data: &str) -> Result<Value, String> {
    let err = |e: std::io::Error| e.to_string();
    fs::create_dir_all(dir).map_err(err)?;
    if op == "list" {
        let mut files = fs::read_dir(dir)
            .map_err(err)?
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_file())
                    && mime(&e.path()).is_some()
                    && e.metadata().is_ok_and(|m| m.len() <= LIMIT)
            })
            .filter_map(|e| e.file_name().into_string().ok())
            .collect::<Vec<_>>();
        files.sort();
        return Ok(json!(files));
    }
    let path = Path::new(name);
    let kind = mime(path).ok_or("Выберите PNG, JPEG или WebP")?;
    if path.file_name() != Some(name.as_ref()) || name.contains(':') {
        return Err("Недопустимое имя файла".into());
    }
    if op == "import" {
        use std::io::Write;
        let bytes = STANDARD.decode(data).map_err(|_| "Ошибка чтения фото")?;
        if bytes.len() as u64 > LIMIT
            || image::guess_format(&bytes).ok() != image::ImageFormat::from_path(path).ok()
        {
            return Err("Проверьте формат и размер фото (до 20 МБ)".into());
        }
        let stem = path.file_stem().unwrap().to_string_lossy();
        for n in 0..10000 {
            let file = if n == 0 {
                name.to_string()
            } else {
                format!("{stem} ({n}).{kind}")
            };
            match fs::File::create_new(dir.join(&file)) {
                Ok(mut f) => {
                    f.write_all(&bytes).map_err(err)?;
                    return Ok(json!(file));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(err(e)),
            }
        }
        return Err("Не удалось подобрать имя файла".into());
    }
    let file = dir.join(path);
    let meta = fs::symlink_metadata(&file).map_err(err)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("Фото недоступно".into());
    }
    let bytes = fs::read(file).map_err(err)?;
    Ok(json!(format!(
        "data:image/{kind};base64,{}",
        STANDARD.encode(bytes)
    )))
}

#[tauri::command]
pub async fn background(op: String, name: String, data: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let app = match std::env::var_os("AI_MATE_PROJECT").map(std::path::PathBuf::from) {
            Some(root) if root.join("scene.json").is_file() => root.parent().ok_or("Нет папки приложения")?.to_owned(),
            _ => super::modules::app_root()?,
        };
        let dir = app.join("desktop/background");
        // Older installers only preserve assets/. Keep existing imports accessible
        // on the first run after upgrading with one of those installers.
        if op == "list" {
            let legacy = app.join("assets/background");
            if legacy.is_dir() {
                fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                for file in library(&legacy, "list", "", "")?
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if let Some(name) = file.as_str() {
                        let target = dir.join(name);
                        if !target.exists() {
                            fs::copy(legacy.join(name), target).map_err(|e| e.to_string())?;
                        }
                    }
                }
            }
        }
        library(&dir, &op, &name, &data)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[test]
fn import_preserves_original_and_rejects_paths() {
    let dir = std::env::temp_dir().join(format!("mate-wall-{}", std::process::id()));
    let data="iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFgAI/ScL1WQAAAABJRU5ErkJggg==";
    assert!(library(&dir, "import", "../x.png", data).is_err());
    assert_eq!(library(&dir, "import", "я.png", data).unwrap(), "я.png");
    assert_eq!(library(&dir, "import", "я.png", data).unwrap(), "я (1).png");
    assert_eq!(
        library(&dir, "read", "я.png", "").unwrap(),
        format!("data:image/png;base64,{data}")
    );
    for file in ["я.png", "я (1).png"] {
        fs::remove_file(dir.join(file)).unwrap()
    }
    fs::remove_dir(dir).unwrap()
}

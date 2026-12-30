use super::*;
use avatar::{Command, Scene};
static SCENE: Mutex<Option<Scene>> = Mutex::new(None);
pub fn speaker() -> Option<api::speech::Speaker> {
    let guard = SCENE.lock().ok()?;
    let scene = guard.as_ref().filter(|s| s.visible && !s.id.is_empty())?;
    Some(api::speech::Speaker {
        session: scene.session,
        actor: scene.id.clone(),
    })
}

pub fn smile_after_reply() {
    let active = SCENE.lock().ok().and_then(|scene| scene.clone());
    if let Some(actor) = active.filter(|s| s.visible && !s.id.is_empty()) {
        std::thread::spawn(move || {
            if let Err(error) = actor.run(Command::Smile) {
                shell::report(error);
            }
        });
    }
}
pub fn scene(cmd: Command, id: &str) -> Result<Scene> {
    let mut guard = SCENE.lock().map_err(err)?;
    let mut s = if matches!(cmd, Command::Choose(_) | Command::Disable) {
        avatar::poll(guard.as_ref(), true)?
    } else {
        guard.clone().unwrap_or_default()
    };
    let cmd = if matches!(cmd, Command::Toggle) && s.visible {
        Command::Disable
    } else {
        cmd
    };
    let id = if id.is_empty() {
        s.id.clone()
    } else {
        id.into()
    };
    s.select(&id);
    let remember_visibility =
        matches!(cmd, Command::Disable | Command::Choose(_) | Command::Toggle);
    let chosen = match &cmd {
        Command::Choose(file) => Some(file.clone()),
        _ => None,
    };
    let mut result = match cmd {
        Command::Refresh => avatar::poll(guard.as_ref(), true),
        other => s.run(other),
    }?;
    if let Some(file) = chosen {
        result.select_file(&file)
    } else {
        result.select(&id);
        if !result.visible && !result.all_hidden() {
            result.select("")
        }
    }
    for message in &result.diagnostics {
        if s.session != result.session || !s.diagnostics.contains(message) {
            shell::report(message.clone());
        }
    }
    if remember_visibility {
        tts::stop();
        if let Err(e) =
            Store::open().and_then(|db| db.set_disabled(result.all_hidden()).map_err(err))
        {
            shell::report(e)
        }
    }
    shell::set_actor((!result.id.is_empty()).then_some(result.visible));
    *guard = Some(result.clone());
    Ok(result)
}
#[cfg(feature="assistant")]
pub fn react(kind: &str, arg: &str) -> Result<String> {
    let s = SCENE
        .lock()
        .map_err(err)?
        .clone()
        .ok_or("Включите персонажа")?;
    s.react(kind, arg)
}

pub(super) fn run(a: Input, _app: tauri::AppHandle) -> Result<Value> {
    let text = a.text;
    Ok(match a.op.as_str() {
        "scene" => {
            let cmd = match a.arg.as_str() {
                "enable" => {
                    let s = scene(Command::Launch, "")?;
                    let file = if s.models.contains(&a.config.model) {
                        a.config.model
                    } else {
                        s.models.first().cloned().ok_or("В библиотеке нет VRM")?
                    };
                    Command::Choose(file)
                }
                "launch" => Command::Launch,
                "editor" => Command::Editor,
                "toggle" => Command::Toggle,
                "disable" => Command::Disable,
                "smile" => Command::Smile,
                "choose" => Command::Choose(a.config.model),
                "rename" => Command::Rename(a.config.name),
                _ => Command::Refresh,
            };
            let s = scene(cmd, &text)?;
            json!(SceneInfo {
                models: s.models,
                file: s.file,
                visible: s.visible,
            })
        }
        #[cfg(feature = "portraits")]
        "portrait" => {
            if !SCENE
                .lock()
                .map_err(err)?
                .as_ref()
                .is_some_and(|s| s.models.contains(&text))
            {
                return Err("Модель не найдена".into());
            }
            json!(thumbnail(
                &text,
                &_app.path().app_cache_dir().map_err(err)?
            )?)
        }
        _ => return Err("Портреты недоступны".into()),
    })
}
#[cfg(feature = "portraits")]
fn thumbnail(file: &str, cache: &std::path::Path) -> Result<String> {
    use base64::Engine;
    use std::hash::{DefaultHasher, Hash, Hasher};
    let root = avatar::root()?.join("assets").canonicalize().map_err(err)?;
    let path = root.join(file).canonicalize().map_err(err)?;
    if !path.starts_with(root) {
        return Err("Нет портрета".into());
    }
    let meta = path.metadata().map_err(err)?;
    let mut hash = DefaultHasher::new();
    (path, meta.len(), meta.modified().map_err(err)?).hash(&mut hash);
    let png = cache.join(format!("portrait-v2-{:x}.png", hash.finish()));
    let encode = |bytes: Vec<u8>| {
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        )
    };
    if let Ok(bytes) = fs::read(&png) {
        return Ok(encode(bytes));
    }
    // Limit memory use for large textured VRMs. Cached images bypass this queue.
    static RENDER: Mutex<()> = Mutex::new(());
    let _lock = RENDER.lock().map_err(err)?;
    if let Ok(bytes) = fs::read(&png) {
        return Ok(encode(bytes));
    }
    let image = avatar::portrait::load_pixels(file).ok_or("Нет портрета")?;
    let mut out = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .map_err(err)?;
    let bytes = out.into_inner();
    let tmp = png.with_extension("tmp");
    if fs::create_dir_all(cache).is_ok() && fs::write(&tmp, &bytes).is_ok() {
        let _ = fs::rename(tmp, png);
    }
    Ok(encode(bytes))
}

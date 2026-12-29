use super::*;
use avatar::{Command, Scene};
use base64::Engine;
use serde_json::{json, Value};
use tauri::Manager;
static SCENE: Mutex<Option<Scene>> = Mutex::new(None);
pub fn mouth() -> Option<avatar::Mouth> {
    let scene = SCENE.lock().ok()?.clone()?;
    avatar::Mouth::connect(&scene)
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
pub fn react(kind:&str,arg:&str)->Result<String>{
    let s=SCENE.lock().map_err(err)?.clone().ok_or("Включите персонажа")?;
    s.react(kind,arg)
}
fn media_status(session:&windows::Media::Control::GlobalSystemMediaTransportControlsSession)->Result<Value>{
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
    let props=session.TryGetMediaPropertiesAsync().and_then(|v|v.get()).map_err(err)?;
    let playing=session.GetPlaybackInfo().and_then(|p|p.PlaybackStatus()).map_err(err)?==Status::Playing;
    let timeline=session.GetTimelineProperties().ok();
    Ok(json!({"playing":playing,"track":props.Title().map_err(err)?.to_string(),"artist":props.Artist().map_err(err)?.to_string(),"album":props.AlbumTitle().map_err(err)?.to_string(),
        "position_sec":timeline.as_ref().and_then(|v|v.Position().ok()).map(|v|v.Duration/10000000),
        "duration_sec":timeline.and_then(|v|v.EndTime().ok()).map(|v|v.Duration/10000000)}))
}
pub fn media(cmd: &str) -> Result<Value> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    let session = Manager::RequestAsync()
        .map_err(err)?
        .get()
        .map_err(err)?
        .GetCurrentSession()
        .map_err(|_|"Нет активного плеера Windows. Для выбора песни используйте play_music.".to_string())?;
    if let Some(action)=cmd.strip_prefix("assistant:"){
        let accepted=match action{
            "play"|"resume"=>session.TryPlayAsync(),
            "stop"=>session.TryStopAsync(),
            "pause"=>session.TryPauseAsync(),
            "next"=>session.TrySkipNextAsync(),
            "prev"=>session.TrySkipPreviousAsync(),
            "status"=>return media_status(&session),
            _=>return Err("Неизвестная команда плеера".into())
        }.map_err(err)?.get().map_err(err)?;
        if !accepted{return Err("Плеер отклонил команду".into())}
        std::thread::sleep(std::time::Duration::from_millis(450));
        let status=media_status(&session)?;
        if matches!(action,"resume"|"play"|"pause"|"stop") && status["playing"]!=matches!(action,"resume"|"play"){
            return Err("Плеер не подтвердил изменение состояния".into())
        }
        return Ok(status)
    }
    match cmd {
        "prev" => {
            session
                .TrySkipPreviousAsync()
                .map_err(err)?
                .get()
                .map_err(err)?;
        }
        "play" => {
            session
                .TryTogglePlayPauseAsync()
                .map_err(err)?
                .get()
                .map_err(err)?;
        }
        "next" => {
            session
                .TrySkipNextAsync()
                .map_err(err)?
                .get()
                .map_err(err)?;
        }
        _ => (),
    }
    let p = session
        .TryGetMediaPropertiesAsync()
        .map_err(err)?
        .get()
        .map_err(err)?;
    let cover = (|| -> Option<String> {
        use windows::Storage::Streams::DataReader;
        let stream = p.Thumbnail().ok()?.OpenReadAsync().ok()?.get().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > 4_000_000 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
        let mut bytes = vec![0; reader.LoadAsync(size as u32).ok()?.get().ok()? as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.thumbnail(240, 240);
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(out.into_inner())
        ))
    })();
    Ok(
        json!({"playing":session.GetPlaybackInfo().and_then(|p|p.PlaybackStatus()).is_ok_and(|s|s==windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing),"name":format!("{}\n{}",p.Title().map_err(err)?,p.Artist().map_err(err)?),"cover":cover}),
    )
}
fn run(a: Input, app: tauri::AppHandle) -> Result<Value> {
    let db = Store::open()?;
    let text = a.text;
    Ok(match a.op.as_str() {
        "source" => {
            let url=tauri::Url::parse(&text).map_err(err)?;
            if url.scheme()!="https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some(){return Err("Нужна ссылка HTTPS".into())}
            general::open(&general::read(&db),url.as_str())?;
            json!(true)
        }
        "voice_install" => json!(tts::install()?),
        "voice_list" => json!(tts::custom_files().map_err(err)?),
        "voice_import" => json!(tts::import_voice().map_err(err)?),
        "voice_folder" => {
            std::process::Command::new("explorer.exe").arg(tts::voice_dir().map_err(err)?).spawn().map_err(err)?;
            json!(true)
        }
        "voice_toggle" => {
            let mut settings = general::read(&db);
            if !settings.voice.enabled && !tts::installed() {
                return Ok(Value::Null);
            }
            settings.voice.enabled = !settings.voice.enabled;
            general::save(&db, &settings)?;
            json!(settings.voice.enabled)
        }
        "voice_preview" | "voice_read" => {
            let mut voice = a.prefs.ok_or("Нет настроек голоса")?.general.voice;
            voice.enabled = true;
            if let Some(speech) = tts::Speech::start(voice) {
                speech.finish(if a.op == "voice_read" { &text } else { "Привет! Теперь я могу говорить. Как прошёл твой день?" });
            }
            json!(true)
        }
        "tool_folder" => json!(rfd::FileDialog::new().set_title("Разрешённая папка").pick_folder().map(|p|p.to_string_lossy().to_string())),
        "index_files" | "search_files" => json!(general::search(
            &a.prefs.ok_or("Нет настроек")?.general,
            &text,
            a.op == "index_files"
        )?),
        "prefs" => {
            if let Some(p) = a.prefs {
                if p.name.trim().is_empty() {
                    return Err("Укажите имя".into());
                }
                general::save(&db, &p.general)?;
                if p.auto != autostart::configure(None).map_err(err)? {
                    autostart::configure(Some(p.auto)).map_err(err)?;
                }
                db.configure(p.scale.clamp(-3, 8), p.collapsed, p.reactions)
                    .map_err(err)?;
                db.set_smile(p.smile).map_err(err)?;
                db.set_close_mode(history::CloseMode::ALL[p.close.min(2) as usize])
                    .map_err(err)?;
                let (old_name, _) = personality(&db)?;
                let template = name_template(&name_template(&p.instruction, &old_name), p.name.trim());
                db.save_companion(p.name.trim(), &template)
                    .map_err(err)?;
            }
            let (scale, collapsed, reactions) = db.preferences();
            let (name, instruction) = personality(&db)?;
            json!(Prefs {
                general: general::read(&db),
                name,
                instruction,
                scale,
                collapsed,
                reactions,
                smile: db.smile().map_err(err)?,
                auto: autostart::configure(None).unwrap_or_default(),
                close: db.close_mode() as u8
            })
        }
        "rename" | "delete" => {
            if a.op == "delete" {
                db.delete(a.id).map_err(err)?;
            } else {
                db.rename(a.id, &text)?;
            }
            json!(db.list().map_err(err)?)
        }
        "draft" => {
            let mut c = if a.id == 0 {
                Chat::default()
            } else {
                db.load(a.id)?
            };
            c.draft = text;
            db.save(&mut c).map_err(err)?;
            json!(page(&db, c)?)
        }
        "copy" | "dots" | "gmail" | "outlook" | "storage" | "cleanup" => {
            if matches!(a.op.as_str(), "copy" | "dots") && !text.is_empty() {
                clipboard_win::set_clipboard_string(&text).map_err(err)?;
            }
            let url = match a.op.as_str() {
                "dots" => "https://chatgpt.com/dots/",
                "gmail" => match text.as_str() {
                    "compose" => "https://mail.google.com/mail/?view=cm&fs=1",
                    "drafts" => "https://mail.google.com/mail/#drafts",
                    "sent" => "https://mail.google.com/mail/#sent",
                    _ => "https://mail.google.com/mail/#inbox",
                },
                "outlook" => match text.as_str() {
                    "compose" => "https://outlook.live.com/mail/0/deeplink/compose",
                    "drafts" => "https://outlook.live.com/mail/0/drafts",
                    "sent" => "https://outlook.live.com/mail/0/sentitems",
                    _ => "https://outlook.live.com/mail/0/inbox",
                },
                "storage" => "ms-settings:storagesense",
                "cleanup" => "ms-settings:storagerecommendations",
                _ => "",
            };
            if !url.is_empty() {
                general::open(&general::read(&db), url)?;
            }
            json!(true)
        }
        "desk" => {
            if let Some(d) = a.board {
                db.save_desktop(serde_json::to_string(&d).map_err(err)?)
                    .map_err(err)?;
                json!(true)
            } else {
                serde_json::from_str(&db.desktop().map_err(err)?.unwrap_or_else(|| "{}".into()))
                    .map_err(err)?
            }
        }
        "cities" => feeds::cities(&text).ok_or("Не удалось загрузить список городов")?,
        "widget_files" => desktop_widgets::files()?,
        "save_card" => {
            desktop_widgets::save_card(&a.arg, &text)?;
            json!(true)
        }
        "ss14" => feeds::ss14().ok_or("Основной и резервный хабы SS14 недоступны")?,
        "weather" => feeds::weather(&text, a.id).ok_or(if text.is_empty() {
            "Нет прогноза. Проверьте геолокацию Windows или укажите город."
        } else {
            "Не удалось загрузить прогноз для города"
        })?,
        "rates" => serde_json::from_str(&feeds::rates().ok_or("Не удалось получить курсы")?)
            .map_err(err)?,
        "temp" => {
            let bytes: u64 = std::fs::read_dir(std::env::temp_dir())
                .map_err(err)?
                .flatten()
                .filter_map(|e| e.metadata().ok())
                .filter(|m| {
                    m.is_file()
                        && m.modified()
                            .ok()
                            .and_then(|t| t.elapsed().ok())
                            .is_some_and(|t| t.as_secs() > 604800)
                })
                .map(|m| m.len())
                .sum();
            json!(format!(
                "Временные файлы старше недели · {:.1} МБ",
                bytes as f64 / 1048576.
            ))
        }
        "chart" => {
            let (x, y) = (text, a.arg);
            let n = a.id.clamp(1, 90) as usize;
            if ![&x, &y].iter().all(|v| {
                !v.is_empty() && v.len() <= 12 && v.bytes().all(|c| c.is_ascii_alphanumeric())
            }) {
                return Err("Проверьте валютную пару".into());
            }
            json!(feeds::history(&x,&y,n))
        }
        "media" => json!(media(&text).map_err(|_| "Нет активного плеера")?),
        "notify" => {
            let w = app.get_window("main").ok_or("Нет окна")?;
            json!(matches!(
                unsafe { shell::balloon(w.hwnd().map_err(err)?.0 as _, text) },
                shell::Action::Notified(true)
            ))
        }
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
                actors: s
                    .actors
                    .iter()
                    .map(|x| (x.id.clone(), x.to_string()))
                    .collect(),
                id: s.id,
                models: s.models,
                file: s.file,
                visible: s.visible,
                editor: s.editor_open
            })
        }
        "portrait" => {
            if !SCENE
                .lock()
                .map_err(err)?
                .as_ref()
                .is_some_and(|s| s.models.contains(&text))
            {
                return Err("Модель не найдена".into());
            }
            json!(thumbnail(&text, &app.path().app_cache_dir().map_err(err)?)?)
        }
        "exit" => {
            shell::exit(&app, true);
            json!(true)
        }
        _ => return Err("Неизвестная команда".into()),
    })
}
#[tauri::command]
pub async fn workspace(input: Input, app: tauri::AppHandle) -> Result<Value> {
    if input.op == "voice_stop" {
        tts::stop();
        return Ok(json!(true));
    }
    if input.op == "voice_installed" {
        return Ok(json!(tts::installed()));
    }
    if input.op == "system" {
        return tauri::async_runtime::spawn_blocking(crate::sensors::sample)
            .await
            .map_err(err);
    }
    if input.op == "discord_status" {
        return Ok(json!(general::discord_status()));
    }
    if input.op == "notices" {
        return Ok(json!(shell::take_notices()));
    }
    tauri::async_runtime::spawn_blocking(move || run(input, app))
        .await
        .map_err(err)?
}

fn thumbnail(file: &str, cache: &std::path::Path) -> Result<String> {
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
    let image = portrait::load_pixels(file).ok_or("Нет портрета")?;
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

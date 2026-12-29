#![cfg_attr(windows, windows_subsystem = "windows")]
mod api;
mod memory;
include!("update.rs");
mod chrome;
mod desktop_widgets;
mod exchange;
mod assistant_tools;
mod tts;
mod shell;
mod workspace;
mod background;
mod sensors;
mod general;
use ai_mate_core::{
    autostart, avatar, connections, feeds, history, portrait, protocol, provider, secret, service,
};
use exchange::stop;

use api::*;
use connections::{preset, Saved, PRESETS};
use history::{Chat, Store};
use provider::Target;
use std::{fs, sync::Mutex, time::Instant};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn saved() -> Result<Saved> {
    let path = connections::path().ok_or("Нет папки данных")?;
    if !path.try_exists().map_err(err)? {
        return Ok(Saved::default());
    }
    serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
}
fn options(s: &Saved) -> Options {
    let mut profiles = s.profiles.clone();
    for name in PRESETS {
        if !profiles.iter().any(|p| p.name == name) {
            profiles.push(preset(name))
        }
    }
    let profiles: Vec<_> = profiles
        .into_iter()
        .map(|p| Config {
            remember: s.keys.contains_key(&p.name),
            name: p.name,
            url: p.url,
            model: p.model,
            effort: p.effort,
            fallback: p.fallback,
            temperature: p.temperature,
            top_p: p.top_p,
            codex: p.codex,
            key: String::new(),
        })
        .collect();
    let active = profiles
        .iter()
        .find(|p| Some(&p.name) == s.active.as_ref())
        .or_else(|| profiles.iter().find(|p| p.codex))
        .unwrap_or(&profiles[0])
        .clone();
    Options { profiles, active }
}
fn resolve(s: &Saved, c: Config) -> Result<Target> {
    let name = c.name.trim().to_owned();
    if name.is_empty() {
        return Err("Введите название".into());
    }
    let url = if c.codex {
        String::new()
    } else {
        provider::endpoint(&c.url)?.to_owned()
    };
    let mut profile = s
        .profiles
        .iter()
        .find(|p| p.name == name && p.url == url && p.codex == c.codex)
        .cloned()
        .unwrap_or_default();
    profile.name = name;
    profile.url = url;
    profile.codex = c.codex;
    profile.model = c.model.trim().into();
    profile.effort = c.effort;
    profile.fallback = c.fallback.trim().into();
    profile.temperature = c.temperature;
    profile.top_p = c.top_p;
    let key = if c.codex {
        String::new()
    } else if !c.key.is_empty() {
        c.key
    } else if s
        .profiles
        .iter()
        .any(|p| p.name == profile.name && p.url == profile.url)
    {
        s.key(&profile)
    } else {
        String::new()
    };
    Ok(Target { profile, key })
}
type Active = Mutex<Option<Target>>;
fn configured(s: &Saved, config: Config, state: &Active) -> Result<Target> {
    let mut target = resolve(s, config)?;
    if target.key.is_empty() && !target.profile.codex {
        if let Some(active) = state.lock().map_err(err)?.as_ref() {
            if active.profile.name == target.profile.name
                && active.profile.url == target.profile.url
            {
                target.key.clone_from(&active.key);
            }
        }
    }
    Ok(target)
}

#[test]
fn session_key_is_scoped_to_profile_and_endpoint() {
    let s = Saved::default();
    let mut c = Config {
        name: "Test".into(),
        url: "https://example.org/v1".into(),
        key: "test-secret".into(),
        ..Default::default()
    };
    let state = Mutex::new(Some(resolve(&s, c.clone()).unwrap()));
    c.key.clear();
    c.model = "different".into();
    assert_eq!(
        configured(&s, c.clone(), &state).unwrap().key,
        "test-secret"
    );
    c.url = "https://example.com/v1".into();
    assert!(configured(&s, c, &state).unwrap().key.is_empty());
}

#[test]
fn settings_do_not_expose_keys() {
    let mut s = Saved::default();
    s.keys.insert("Ollama".into(), vec![123, 45, 67]);
    let value = serde_json::to_value(options(&s)).unwrap();
    assert!(value["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p.get("key").is_none()));
}
#[tauri::command]
fn settings(state: tauri::State<Active>) -> Result<Options> {
    let s = saved()?;
    let o = options(&s);
    let active=resolve(&s,o.active.clone())?;
    exchange::prepare(active.clone());
    *state.lock().map_err(err)?=Some(active);
    Ok(o)
}
#[tauri::command]
async fn models(
    config: Config,
    state: tauri::State<'_, Active>,
) -> Result<Vec<(String, Vec<String>)>> {
    let target = configured(&saved()?, config, &state)?;
    tauri::async_runtime::spawn_blocking(move || target.model_catalog())
        .await
        .map_err(err)?
}
#[tauri::command]
fn apply(config: Config, state: tauri::State<Active>) -> Result<Options> {
    let mut s = saved()?;
    let remember = config.remember;
    let t = configured(&s, config, &state)?;
    let p = &t.profile;
    if !p.codex && p.model.is_empty() {
        return Err("Укажите модель".into());
    }
    s.keys.remove(&p.name);
    if remember && !t.key.is_empty() {
        s.keys.insert(
            p.name.clone(),
            secret::protect(t.key.as_bytes(), &p.url, true).ok_or("Не удалось защитить ключ")?,
        );
    }
    s.profiles.retain(|v| v.name != p.name);
    s.profiles.push(p.clone());
    s.active = Some(p.name.clone());
    write_profiles(&s)?;
    *state.lock().map_err(err)? = Some(t);
    Ok(options(&s))
}
#[tauri::command]
fn forget(config: Config, state: tauri::State<Active>) -> Result<Options> {
    let mut s = saved()?;
    s.profiles.retain(|p| p.name != config.name);
    s.keys.remove(&config.name);
    let reset = state
        .lock()
        .map_err(err)?
        .as_ref()
        .is_some_and(|t| t.profile.name == config.name);
    if reset {
        s.active = None;
    }
    write_profiles(&s)?;
    let o = options(&s);
    if reset {
        *state.lock().map_err(err)? = Some(resolve(&s, o.active.clone())?);
    }
    Ok(o)
}
fn write_profiles(s: &Saved) -> Result<()> {
    let path = connections::path().ok_or("Нет папки данных")?;
    fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(&s).map_err(err)?).map_err(err)?;
    fs::rename(tmp, path).map_err(err)
}
fn page(db: &Store, c: Chat) -> Result<Page> {
    Ok(Page {
        actions:c.turns.iter().map(|t|t.actions.clone()).collect(),
        memory_notice: None,
        chats: db.list().map_err(err)?,
        id: c.id,
        draft: c.draft,
        tokens: c.turns.iter().map(|t| t.usage.total).collect(),
        generated:c.turns.iter().map(|t|t.generated.clone()).collect(),
        previews:c.turns.iter().map(|t|t.previews.clone()).collect(),
        models: c.turns.iter().map(|t| t.profile.as_ref().map(|p| p.model.clone())).collect(),
        reasoning: c.turns.iter().map(|t| Reasoning {
            text: {
                let (inline,_)=provider::split_thought(&t.answer);
                if t.reasoning.is_empty(){inline.to_owned()}else{t.reasoning.clone()}
            },
            ms: t.reasoning_ms,
            summary: t.profile.as_ref().is_some_and(|p| p.codex),
        }).collect(),
        turns: c
            .turns
            .into_iter()
            .map(|t| (t.display.unwrap_or(t.question), provider::split_thought(&t.answer).1.to_owned()))
            .collect(),
    })
}
#[tauri::command]
async fn open_chat(id: i64) -> Result<Page> {
    tts::stop();
    let db = Store::open()?;
    let c = if id == 0 {
        Chat::default()
    } else {
        db.load(id)?
    };
    page(&db, c)
}
fn personality(db: &Store) -> Result<(String, String)> {
    let (name, template) = db.companion().map_err(err)?
        .unwrap_or_else(|| ("Альма".into(), DEFAULT_INSTRUCTION.into()));
    let template = companion_template(&template, &name);
    Ok((name, template))
}

fn companion_template(text: &str, name: &str) -> String {
    let template = name_template(text, name);
    let legacy=DEFAULT_INSTRUCTION.replace("Используй доступные инструменты по делу. Сообщай только о подтверждённых действиях.","Не вызывай инструменты и не приписывай себе действий за пределами чата.");
    if template.replace("\r\n","\n").trim()==legacy || template.replace("\r\n", "\n").trim() == "Тебя зовут {name}.\nОтвечай на языке пользователя. Только текст, без инструментов и файлов." {
        return DEFAULT_INSTRUCTION.into();
    }
    template
}

fn name_template(text: &str, name: &str) -> String {
    if name.is_empty() || name == "{name}" { return text.into(); }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.split("{name}").map(|part| {
        let mut out = String::new();
        let mut last = 0;
        for (start, _) in part.match_indices(name) {
            let end = start + name.len();
            if part[..start].chars().next_back().is_some_and(word)
                || part[end..].chars().next().is_some_and(word) {continue}
            out.push_str(&part[last..start]);
            out.push_str("{name}");
            last = end;
        }
        out.push_str(&part[last..]);
        out
    }).collect::<Vec<_>>().join("{name}")
}

fn instruction(db: &Store) -> Result<String> {
    let (name, template) = personality(db)?;
    let prefix = if template.starts_with("Тебя зовут {name}.") { "" } else { "Тебя зовут {name}.\n" };
    Ok(format!("{prefix}{template}\nФото отправляй как ![описание](прямая HTTPS-ссылка на изображение). Не выдумывай ссылки.").replace("{name}", &name))
}

#[test]
fn personality_uses_name_tokens() {
    assert_eq!(companion_template("Тебя зовут Луна.\r\nОтвечай на языке пользователя. Только текст, без инструментов и файлов.", "Луна"), DEFAULT_INSTRUCTION);
    assert_eq!(companion_template("Говори кратко.", "Луна"), "Говори кратко.");
    assert_eq!(name_template("Альма, {name}, Альманах", "Альма"), "{name}, {name}, Альманах");
    assert_eq!(name_template("{name}", "name"), "{name}");
}

fn thumbnail(url:&str)->Option<String>{
    use base64::{Engine,engine::general_purpose::STANDARD};
    if url.starts_with("data:text/plain;base64,"){return Some(url.to_owned())}
    if !url.starts_with("data:image/"){return None}
    let bytes=STANDARD.decode(url.split_once(',')?.1).ok()?;
    let reader=image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let img=reader.decode().ok()?.thumbnail(1600,1600).to_rgb8();
    let mut out=Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out,84).encode_image(&img).ok()?;
    Some(format!("data:image/jpeg;base64,{}",STANDARD.encode(out)))
}
fn converse(db: &Store, target: Target, input: Input, deltas: tauri::ipc::Channel<protocol::Reply>) -> Result<Page> {
    let mut target = target;
    if input.arg == "fallback" && !target.profile.fallback.is_empty() {
        target.profile.model = target.profile.fallback.clone();
    }
    let Input {
        id,
        mut text,
        cut,
        files,
        ..
    } = input;
    let original = text.clone();
    use base64::Engine;
    let display=(!files.is_empty()).then(||original.clone());
    let mut previews=Vec::new();
    let mut outgoing=Vec::new();
    for (name,url) in files {
        if let Some(data)=url.strip_prefix("data:text/plain;base64,"){
            let bytes=base64::engine::general_purpose::STANDARD.decode(data).map_err(err)?;
            text.push_str(&format!("\n{name}\n{}",String::from_utf8_lossy(&bytes)));
            previews.push((name,url));
        }else{
            text.push_str(&format!("\n[Вложение: {name}]"));
            previews.push((name.clone(),url.clone()));
            outgoing.push((name,url));
        }
    }
    let files=outgoing;
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Введите сообщение".into());
    }
    let mut c = if id == 0 {
        Chat::default()
    } else {
        db.load(id)?
    };
    let general=general::read(&db);
    if general.block_files && !previews.is_empty(){return Err("Вложения отключены".into())}
    let context=if general.no_context {vec![]}else{c.context(&target.profile, cut.filter(|&n| n < c.turns.len()))};
    let mut instruction = instruction(db)?;
    let (memory, after_reply) = memory::prepare(
        &mut instruction,
        !general.no_context,
        &original,
        cut.is_none() && input.arg != "fallback",
    );
    let start = Instant::now();
    let tools=assistant_tools::configure(&general,target.profile.codex,input.without_tools,&mut instruction);
    let (answer, usage, reasoning, actions, generated) = exchange::ask(protocol::Request::Converse {
        tools,
        memory,
        target: target.clone(),
        chat: id,
        text: text.clone(),
        history: context,
        instruction,
        files,
        image: None,
    }, deltas, general.voice)?;
    if id != 0 {
        let latest = db.load(id)?;
        if serde_json::to_value(&latest.turns).map_err(err)?
            != serde_json::to_value(&c.turns).map_err(err)?
        {
            return Err("Диалог изменён в другом окне. Откройте его заново.".into());
        }
        c = latest;
    }
    if c.draft.trim() == original.trim() || cut.is_none() {
        c.draft.clear()
    }
    if let Some(n) = cut {
        c.turns.truncate(n);
    }
    if db.preferences().2 {
        avatar::bubble(&answer);
    }
    let elapsed_ms=start.elapsed().as_millis() as u64;
    for (_,url) in &mut previews{*url=thumbnail(url).unwrap_or_default()}
    let used_emotion = actions.iter().any(|a|a.key=="emotion");
    c.turns.push(history::Turn {
        actions,previews,display,generated,
        question: text,
        answer,
        reasoning: reasoning.text,
        reasoning_ms: reasoning.ms,
        profile: Some(target.profile.clone()),
        elapsed_ms,
        usage,
        ..Default::default()
    });
    db.save(&mut c).map_err(err)?;
    let memory_notice = after_reply.run(&c, target, !general.no_context);
    if !used_emotion && db.smile().unwrap_or(false) {
        workspace::smile_after_reply();
    }
    let mut result = page(db, c)?;
    result.memory_notice = memory_notice;
    Ok(result)
}
#[tauri::command]
async fn send_message(input: Input, deltas: tauri::ipc::Channel<protocol::Reply>, state: tauri::State<'_, Active>) -> Result<Page> {
    let target = state
        .lock()
        .map_err(err)?
        .clone()
        .ok_or("Выберите подключение")?;
    tauri::async_runtime::spawn_blocking(move || converse(&Store::open()?, target, input, deltas))
        .await
        .map_err(err)?
}
fn local_only(
    handler: impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    move |invoke| {
        if invoke.message.webview_ref().label().starts_with("widget-")
            && invoke.message.command() == "widget_action"
        {
            return handler(invoke);
        }
        if invoke.message.webview_ref().label() != "main" {
            invoke.resolver.reject("Недоступно");
            return true;
        }
        handler(invoke)
    }
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--core") {
        let _ = service::serve(std::io::stdin().lock(), std::io::stdout().lock());
        return;
    }
    let Some(_instance) =
        shell::acquire_or_restore(std::env::args().nth(1).as_deref() != Some("--autostart"))
    else {
        return;
    };
    if let Ok(db)=Store::open(){general::startup(&general::read(&db))}
    tauri::Builder::default()
        .setup(shell::setup)
        .on_window_event(shell::close)
        .manage(Active::default())
        .invoke_handler(local_only(tauri::generate_handler![
            updates, chrome::chrome,
            desktop_widgets::desktop_widget,
            desktop_widgets::widget_action,
            workspace::workspace,
            background::background,
            exchange::stop, assistant_tools::tool_decision,
            open_chat,
            send_message,
            memory::memory,
            memory::extraction::analyze_chat,
            settings,
            models,
            forget,
            apply
        ]))
        .run(tauri::generate_context!())
        .expect("Не удалось запустить AI Mate");
}

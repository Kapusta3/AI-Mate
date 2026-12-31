use super::*;
fn saved() -> Result<Saved> {
    let path = connections::path().ok_or("Нет папки данных")?;
    if !path.try_exists().map_err(err)? {
        return Ok(Saved::default());
    }
    let mut saved: Saved = serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)?;
    for profile in &mut saved.profiles {
        profile.normalize_model();
    }
    Ok(saved)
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
        provider::codex_endpoint(&c.url)?.to_owned()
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
    profile.normalize_model();
    let key = if profile.is_secret() || (c.codex && !profile.is_alma()) {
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
pub(super) type Active = Mutex<Option<Target>>;
fn configured(s: &Saved, config: Config, state: &Active) -> Result<Target> {
    let mut target = resolve(s, config)?;
    if target.key.is_empty() && (!target.profile.codex || target.profile.is_alma()) {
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
fn alma_password_is_scoped_to_alma() {
    let saved = Saved::default();
    let mut config = options(&saved)
        .profiles
        .into_iter()
        .find(Config::is_alma)
        .unwrap();
    config.key = "session password".into();
    let active = Mutex::new(Some(resolve(&saved, config.clone()).unwrap()));
    config.key.clear();
    assert_eq!(
        configured(&saved, config.clone(), &active).unwrap().key,
        "session password"
    );
    config.key = "replacement".into();
    assert_eq!(
        configured(&saved, config.clone(), &active).unwrap().key,
        "replacement"
    );
    config.url.clear();
    assert!(configured(&saved, config, &active).unwrap().key.is_empty());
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
pub fn settings(state: tauri::State<Active>) -> Result<Options> {
    let s = saved()?;
    let o = options(&s);
    let active = resolve(&s, o.active.clone())?;
    exchange::prepare(active.clone());
    *state.lock().map_err(err)? = Some(active);
    Ok(o)
}
#[tauri::command]
pub async fn models(
    config: Config,
    state: tauri::State<'_, Active>,
) -> Result<Vec<(String, Vec<String>)>> {
    let target = configured(&saved()?, config, &state)?;
    tauri::async_runtime::spawn_blocking(move || target.model_catalog())
        .await
        .map_err(err)?
}
#[tauri::command]
pub async fn apply(config: Config, state: tauri::State<'_, Active>) -> Result<Options> {
    let remember = config.remember;
    let t = configured(&saved()?, config, &state)?;
    let t = if t.profile.is_alma() {
        tauri::async_runtime::spawn_blocking(move || {
            t.model_catalog()?;
            Ok::<_, String>(t)
        })
        .await
        .map_err(err)??
    } else {
        t
    };
    let mut s = saved()?;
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
pub fn forget(config: Config, state: tauri::State<Active>) -> Result<Options> {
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

use super::*;
#[cfg(feature = "windows")]
pub use mate_windows::general::{connect, discord_status, open};
#[cfg(not(feature = "windows"))]
pub fn open(_: &General, _: &str) -> Result<()> {
    Err("Интеграции Windows отключены".into())
}
#[cfg(not(feature = "windows"))]
fn connect(_: bool) {}
#[cfg(not(feature = "windows"))]
pub fn discord_status() -> Option<String> {
    None
}

pub fn read(db: &Store) -> General {
    db.general()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| {
            let mut g = General {
                minimized: true,
                ..Default::default()
            };
            if Store::temporary() {
                g.tools.disabled = true;
                g.block_files = cfg!(feature = "sqlite");
                g.no_context = cfg!(feature = "sqlite");
            }
            g
        })
}
pub fn startup(g: &General) {
    if g.voice.enabled {
        tts::configure(&g.voice);
    }
    if g.discrete {
        let flags = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").unwrap_or_default();
        std::env::set_var(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            format!("{flags} --force-high-performance-gpu"),
        );
    }
    if g.discord {
        connect(true)
    }
}
pub fn save(db: &Store, g: &General) -> Result<()> {
    let old = read(db);
    db.save_general(serde_json::to_string(g).map_err(err)?)
        .map_err(err)?;
    if old.discord != g.discord {
        connect(g.discord)
    }
    if old.voice != g.voice {
        tts::configure(&g.voice);
    }
    Ok(())
}
pub fn search(g: &General, q: &str, rebuild: bool) -> Result<Vec<String>> {
    #[cfg(feature = "windows")]
    if mate_windows::general::search(g, q, rebuild)? {
        return Ok(vec![]);
    }
    #[cfg(not(feature = "windows"))]
    if !rebuild && matches!(g.search.as_str(), "windows" | "everything") {
        return Err("Интеграции Windows отключены".into());
    }
    if !rebuild && q.trim().is_empty() {
        return Err("Введите имя файла".into());
    }
    mate_storage::search(g, q, rebuild)
}

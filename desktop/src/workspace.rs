use super::*;
mod scene;
mod voice;
#[cfg(feature="windows")]
use mate_windows::media;
#[cfg(feature="assistant")]
pub use scene::react;
pub use scene::{scene, smile_after_reply, speaker};
use serde_json::{json, Value};
use tauri::Manager;
fn run(a: Input, app: tauri::AppHandle) -> Result<Value> {
    match a.op.as_str() {
        "scene" | "portrait" => return scene::run(a, app),
        op if op.starts_with("voice_") => return voice::run(a),
        _ => {}
    }
    let text = a.text;
    Ok(match a.op.as_str() {
        "source" => {
            let url = tauri::Url::parse(&text).map_err(err)?;
            if url.scheme() != "https"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err("Нужна ссылка HTTPS".into());
            }
            general::open(&general::read(&Store::open()?), url.as_str())?;
            json!(true)
        }
        "tool_folder" => json!(rfd::FileDialog::new()
            .set_title("Разрешённая папка")
            .pick_folder()
            .map(|p| p.to_string_lossy().to_string())),
        "index_files" | "search_files" => json!(general::search(
            &a.prefs.ok_or("Нет настроек")?.general,
            &text,
            a.op == "index_files"
        )?),
        "prefs" => {
            let db = Store::open()?;
            if let Some(p) = a.prefs {
                if p.name.trim().is_empty() {
                    return Err("Укажите имя".into());
                }
                general::save(&db, &p.general)?;
                #[cfg(feature="windows")]
                if p.auto != autostart::configure(None).map_err(err)? {
                    autostart::configure(Some(p.auto)).map_err(err)?;
                }
                db.configure(p.scale.clamp(-3, 8), p.collapsed, p.reactions)
                    .map_err(err)?;
                db.set_smile(p.smile).map_err(err)?;
                db.set_close_mode(history::CloseMode::ALL[p.close.min(2) as usize])
                    .map_err(err)?;
                let (old_name, _) = personality(&db)?;
                let template =
                    name_template(&name_template(&p.instruction, &old_name), p.name.trim());
                db.save_companion(p.name.trim(), &template).map_err(err)?;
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
                #[cfg(not(feature="windows"))]
                auto: false,
                #[cfg(feature="windows")]
                auto: autostart::configure(None).unwrap_or_default(),
                close: db.close_mode() as u8
            })
        }
        "rename" | "delete" => {
            let db = Store::open()?;
            if a.op == "delete" {
                db.delete(a.id).map_err(err)?;
            } else {
                db.rename(a.id, &text)?;
            }
            json!(db.list().map_err(err)?)
        }
        "chat_approval" => {
            let db = Store::open()?;
            let id = db
                .set_approval_mode(a.id, a.approval_mode, &text)
                .map_err(err)?;
            if a.id == 0 {
                json!(page(&db, db.load(id)?)?)
            } else {
                Value::Null
            }
        }
        "draft" => {
            let db = Store::open()?;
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
                #[cfg(feature="windows")]
                mate_windows::copy(&text)?;
                #[cfg(not(feature="windows"))]
                return Err("Интеграции Windows отключены".into());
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
                general::open(&general::read(&Store::open()?), url)?;
            }
            json!(true)
        }
        "desk" => {
            let db = Store::open()?;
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
        #[cfg(not(feature="widgets"))]
        "widget_files" => json!({}),
        #[cfg(feature="widgets")]
        "widget_files" => mate_widgets::files(&modules::app_root()?)?,
        #[cfg(feature="widgets")]
        "save_card" => {
            mate_widgets::save_card(&modules::app_root()?, &a.arg, &text)?;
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
            json!(feeds::history(&x, &y, n))
        }
        #[cfg(feature="windows")]
        "media" => json!(media(&text).map_err(|_| "Нет активного плеера")?),
        "notify" => {
            let w = app.get_window("main").ok_or("Нет окна")?;
            json!(matches!(
                unsafe { shell::balloon(w.hwnd().map_err(err)?.0 as _, text) },
                shell::Action::Notified(true)
            ))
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
    #[cfg(feature="windows")]
    if input.op == "system" {
        return tauri::async_runtime::spawn_blocking(mate_windows::sensors::sample)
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

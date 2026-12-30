use super::*;
pub(super) fn run(a: Input) -> Result<Value> {
    let text = a.text;
    Ok(match a.op.as_str() {
        "voice_installed" => json!(tts::installed()),
        "voice_install" => tts::control("--install")?,
        "voice_list" if modules::speech().is_none() => json!([]),
        "voice_list" => tts::control("--list")?,
        "voice_import" => tts::control("--import")?,
        "voice_folder" => {
            std::process::Command::new("explorer.exe")
                .arg(
                    tts::control("--folder")?
                        .as_str()
                        .ok_or("Нет папки голосов")?,
                )
                .spawn()
                .map_err(err)?;
            json!(true)
        }
        "voice_toggle" => {
            let db = Store::open()?;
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
            let speech = tts::Speech::start(voice).ok_or("Модуль озвучки недоступен")?;
            speech.finish(if a.op == "voice_read" {
                &text
            } else {
                "Привет! Теперь я могу говорить. Как прошёл твой день?"
            });
            json!(true)
        }
        _ => return Err("Неизвестная команда озвучки".into()),
    })
}

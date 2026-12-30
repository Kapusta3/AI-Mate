use super::*;
use serde_json::{json, Value};
use std::io::{self, BufRead};

pub fn serve() -> Result<()> {
    let mut speech = None;
    for line in io::stdin().lock().lines() {
        match serde_json::from_str::<SpeechCommand>(&line?)? {
            SpeechCommand::Configure(voice) => {
                speech = None;
                configure(&voice);
            }
            SpeechCommand::Start(voice, speaker) => speech = Speech::start(voice, speaker),
            SpeechCommand::Push(text) => {
                if let Some(active) = &mut speech {
                    active.push(&text);
                }
            }
            SpeechCommand::Finish(text) => {
                if let Some(active) = speech.take() {
                    active.finish(&text);
                }
            }
            SpeechCommand::Cancel => {
                speech = None;
                stop();
            }
        }
    }
    stop();
    Ok(())
}

pub fn control(op: &str) -> Result<Value> {
    Ok(match op {
        "--installed" => json!(installed()),
        "--install" => json!(install()?),
        "--list" => json!(custom_files()?),
        "--folder" => json!(voice_dir()?),
        "--import" => json!(import_voice()?),
        _ => anyhow::bail!("Неизвестная команда озвучки"),
    })
}

use crate::provider::Profile;
use std::path::PathBuf;
pub const CHATGPT: &str = "ChatGPT · Codex";
pub const PRESETS: [&str; 5] = [CHATGPT, "Ollama", "LM Studio", "llama.cpp", "OpenAI API"];

pub fn preset(name: &str) -> Profile {
    let url = match name {
        "Ollama" => "http://127.0.0.1:11434/v1",
        "LM Studio" => "http://127.0.0.1:1234/v1",
        "llama.cpp" => "http://127.0.0.1:8080/v1",
        "OpenAI API" => "https://api.openai.com/v1",
        _ => "",
    };
    Profile {
        name: name.into(),
        url: url.into(),
        codex: name == CHATGPT,
        model: String::new(),
        ..Default::default()
    }
}
pub fn path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    };
    Some(base.join("AI Mate").join("connections.json"))
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub keys: std::collections::BTreeMap<String, Vec<u8>>,
    pub profiles: Vec<Profile>,
    pub active: Option<String>,
}
impl Saved {
    pub fn key(&self, p: &Profile) -> String {
        self.keys
            .get(&p.name)
            .and_then(|b| crate::secret::protect(b, &p.url, false))
            .and_then(|s| String::from_utf8(s).ok())
            .unwrap_or_default()
    }
}

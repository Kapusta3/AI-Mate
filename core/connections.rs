use crate::provider::Profile;
use std::path::PathBuf;
pub const CHATGPT: &str = "ChatGPT · Codex";
pub const ALMA_AI: &str = "Alma AI";
pub const ALMA_MODEL: &str = "gpt-6-astra";
pub const SECRET_DEEPSEEK: &str = "Секретный DeepSeek API";
pub use mate_contracts::{ALMA_URL, SECRET_URL};
pub const SECRET_MODEL: &str = "deepseek-secret";
pub const PRESETS: [&str; 7] = [
    CHATGPT,
    ALMA_AI,
    SECRET_DEEPSEEK,
    "Ollama",
    "LM Studio",
    "llama.cpp",
    "OpenAI API",
];

pub fn preset(name: &str) -> Profile {
    let url = match name {
        ALMA_AI => ALMA_URL,
        SECRET_DEEPSEEK => SECRET_URL,
        "Ollama" => "http://127.0.0.1:11434/v1",
        "LM Studio" => "http://127.0.0.1:1234/v1",
        "llama.cpp" => "http://127.0.0.1:8080/v1",
        "OpenAI API" => "https://api.openai.com/v1",
        _ => "",
    };
    Profile {
        name: name.into(),
        url: url.into(),
        codex: matches!(name, CHATGPT | ALMA_AI),
        model: match name {
            ALMA_AI => ALMA_AI.into(),
            SECRET_DEEPSEEK => SECRET_MODEL.into(),
            _ => String::new(),
        },
        ..Default::default()
    }
}
impl Profile {
    pub fn is_alma(&self) -> bool {
        self.codex && self.url == ALMA_URL
    }

    pub fn is_secret(&self) -> bool {
        !self.codex && self.url.trim_end_matches('/') == SECRET_URL
    }

    pub fn normalize_model(&mut self) {
        if self.codex && self.url == "ssh://ai-mate-vps" {
            self.url = ALMA_URL.into();
        }
        if self.is_secret() {
            self.model = SECRET_MODEL.into();
            self.fallback.clear();
            self.effort.clear();
        }
        if self.is_alma() {
            if self.model != ALMA_AI && self.model != ALMA_MODEL {
                self.effort.clear();
            }
            self.model = ALMA_AI.into();
            self.fallback.clear();
        }
    }

    pub fn codex_model(&self) -> &str {
        if self.is_alma() { ALMA_MODEL } else { &self.model }
    }
}

#[test]
fn alma_pins_old_profiles_and_leaves_local_models_alone() {
    let mut p = preset(ALMA_AI);
    assert_eq!(p.model, "Alma AI");
    p.url = "ssh://ai-mate-vps".into();
    p.model = "other".into();
    p.fallback = "fallback".into();
    p.effort = "unknown".into();
    p.normalize_model();
    assert_eq!(p.url, ALMA_URL);
    assert_eq!(p.codex_model(), "gpt-6-astra");
    assert_eq!(p.model, ALMA_AI);
    assert!(p.fallback.is_empty() && p.effort.is_empty());
    let mut local = preset(CHATGPT);
    local.model = "other".into();
    local.normalize_model();
    assert_eq!(local.codex_model(), "other");
}
pub fn path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    };
    Some(base.join("AI Mate").join("connections.json"))
}

#[test]
fn secret_provider_is_local() {
    let profile = preset("Секретный DeepSeek API");
    assert!(PRESETS.contains(&profile.name.as_str()));
    assert!(!profile.codex && !profile.model.is_empty());
    let target = crate::provider::Target { profile, ..Default::default() };
    assert_eq!(target.models().unwrap(), [SECRET_MODEL]);
    let (answer, usage) = target.chat(&[], "test", &[], "").unwrap();
    assert!(crate::deepseek::REPLIES.contains(&answer.as_str()));
    assert_eq!(usage, None);
}

#[test]
fn codex_transport_is_explicit_and_persistent() {
    use crate::provider::codex_endpoint;
    let local = preset(CHATGPT);
    assert!(local.codex && local.url.is_empty());
    assert!(PRESETS.contains(&"Alma AI"));
    let remote = preset(ALMA_AI);
    assert_ne!(remote.name, local.name);
    let saved = serde_json::to_string(&remote).unwrap();
    let restored: Profile = serde_json::from_str(&saved).unwrap();
    assert!(restored.codex);
    assert_eq!(codex_endpoint(&restored.url).unwrap(), ALMA_URL);
    assert!(codex_endpoint("ssh://other-host").is_err());
    assert!(codex_endpoint("-oProxyCommand=invalid").is_err());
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

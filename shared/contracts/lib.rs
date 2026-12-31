//! Wire types shared by the client, the WASM interface and local services.
use serde::{Deserialize, Serialize};
pub mod activity;
mod board_action;
pub mod catalog;
mod usage;
pub mod speech;
pub use activity::Activity;
pub use board_action::BoardAction;
pub use usage::TokenUsage;
pub const ALMA_URL: &str = "alma://vps";
pub const SECRET_URL: &str = "https://secret-deepseek.invalid/v1";

impl Config {
    pub fn is_alma(&self) -> bool {
        self.codex && self.url == ALMA_URL
    }

    pub fn is_secret(&self) -> bool {
        !self.codex && self.url.trim_end_matches('/') == SECRET_URL
    }
}

pub const DEFAULT_INSTRUCTION: &str = "Тебя зовут {name}. Ты собеседница в AI Mate. Говори о себе в женском роде.\n\
Отвечай на языке собеседника и в его тоне. Продолжай разговор с текущей реплики. На приветствие или короткую фразу отвечай просто и тепло, без повторного знакомства и дежурных предложений помощи.\n\
Если спросят, что ты умеешь, приведи пару конкретных примеров. Работай с сообщениями и вложениями в чате. Используй доступные инструменты по делу. Сообщай только о подтверждённых действиях.";
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Config {
    pub name: String,
    pub url: String,
    pub model: String,
    #[serde(default)]
    pub fallback: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub temperature: Option<u8>,
    #[serde(default)]
    pub top_p: Option<u8>,
    pub codex: bool,
    pub remember: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Options {
    pub profiles: Vec<Config>,
    pub active: Config,
}
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Reasoning {
    pub text: String,
    pub ms: Option<u64>,
    pub summary: bool,
}
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Page {
    #[serde(default)] pub approval_mode: catalog::ApprovalMode,
    #[serde(default)] pub generated: Vec<Vec<String>>,
    #[serde(default)] pub actions: Vec<Vec<Activity>>,
    #[serde(default)]
    pub memory_notice: Option<String>,
    pub chats: Vec<(i64, String, i64, usize)>,
    #[serde(default)]
    pub usage: Vec<TokenUsage>,
    pub id: i64,
    pub previews:Vec<Vec<(String,String)>>,
    pub turns: Vec<(String, String)>,
    pub draft: String,
    #[serde(default)]
    pub models: Vec<Option<String>>,
    #[serde(default)]
    pub reasoning: Vec<Reasoning>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Layout {
    pub tiles: Vec<[i32; 4]>,
    #[serde(default)]
    pub extensions: Vec<String>,
    pub more: Vec<bool>,
    pub pairs: [[String; 2]; 2],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            extensions: vec![],
            tiles: vec![
                [0, 0, 4, 4],
                [4, 0, 4, 4],
                [8, 0, 3, 3],
                [8, 3, 4, 4],
                [0, 4, 3, 2],
                [3, 4, 2, 2],
                [0, 6, 4, 3],
                [5, 4, 2, 2],
                [4, 6, 4, 2],
                [8, 7, 4, 2],
                [0, 9, 6, 5],
                [6, 9, 3, 2],
            ],
            more: vec![false; 5],
            pairs: [["USD".into(), "EUR".into()], ["BTC".into(), "USD".into()]],
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub favorites: Vec<String>,
    pub recent_tracks: Vec<String>,
    pub sensors: [bool; 4],
    pub quotes: std::collections::HashMap<String, Vec<(i64, f64)>>,
    pub layout: Layout,
    pub lists: Vec<String>,
    pub groups: Vec<usize>,
    pub daily: Vec<bool>,
    pub off: Vec<bool>,
    pub timers: Vec<i64>,
    pub notes: Vec<String>,
    pub tasks: Vec<(String, bool)>,
    pub events: Vec<(String, String)>,
    pub alarms: Vec<(i64, String)>,
    pub city: String,
    pub city_id: i64,
    pub hidden: [bool; 7],
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct General {
    pub tools: catalog::Permissions,
    pub voice: Voice,
    pub week: String,
    pub expanded: bool,
    pub minimized: bool,
    pub discrete: bool,
    pub browser: String,
    pub background: bool,
    pub fullscreen: bool,
    pub search: String,
    pub folder: String,
    pub exclude: String,
    pub discord: bool,
    pub no_context: bool,
    pub block_files: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Voice {
    pub enabled: bool,
    pub engine: String,
    pub speaker: String,
    pub speed: u16,
    pub volume: u8,
    pub lips: bool,
}
impl Voice {
    pub const SPEAKERS: [&'static str; 10] = ["F1","F2","F3","F4","F5","M1","M2","M3","M4","M5"];
}
impl Default for Voice {
    fn default() -> Self {
        Self {enabled:false, engine:"supertonic-3".into(), speaker:"F1".into(), speed:100, volume:80, lips:true}
    }
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub general: General,
    pub name: String,
    pub instruction: String,
    pub auto: bool,
    pub close: u8,
    pub scale: i16,
    pub collapsed: bool,
    pub reactions: bool,
    pub smile: bool,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SceneInfo {
    pub models: Vec<String>,
    pub file: String,
    pub visible: bool,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    pub approval_mode: catalog::ApprovalMode,
    pub without_tools: bool,
    pub id: i64,
    pub text: String,
    pub op: String,
    pub arg: String,
    pub config: Config,
    pub prefs: Option<Prefs>,
    pub board: Option<Data>,
    pub cut: Option<usize>,
    pub files: Vec<(String, String)>,
}

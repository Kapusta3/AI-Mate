use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalMode {
    #[default]
    Request,
    Auto,
    Full,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Activity {
    pub key: String,
    pub outcome: String,
    pub elapsed_ms: u64,
    pub id: String,
    pub title: String,
    pub detail: String,
    pub status: String,
    #[serde(default)]
    pub sources: Vec<(String, String)>,
}

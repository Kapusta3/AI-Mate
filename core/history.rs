use crate::provider::Profile;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Turn {
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub generated: Vec<String>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub actions: Vec<crate::activity::Activity>,
    #[serde(flatten)]
    pub usage: crate::provider::TokenUsage,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub previews:Vec<(String,String)>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub display:Option<String>,
    pub question: String,
    pub answer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reasoning: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_ms: Option<u64>,
    // Preserve explanations from older versions when a chat is saved again.
    #[serde(default, rename = "explanation", skip_serializing_if = "String::is_empty")]
    pub legacy_explanation: String,
    pub profile: Option<Profile>,
    pub elapsed_ms: u64,
}
#[derive(Default, Clone)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub turns: Vec<Turn>,
    pub draft: String,
}
impl Chat {
    pub fn context(&self, p: &Profile, limit: Option<usize>) -> Vec<(String, String)> {
        let mut history: Vec<_> = self.turns[..limit.unwrap_or(self.turns.len())]
            .iter()
            .rev()
            .take_while(|t| {
                t.profile
                    .as_ref()
                    .is_some_and(|v| v.name == p.name && v.url == p.url && v.codex == p.codex)
            })
            .take(12)
            .map(|t| (t.question.clone(), crate::provider::split_thought(&t.answer).1.to_owned()))
            .collect();
        history.reverse();
        history
    }
    pub fn name(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.turns
            .first()
            .map(|t| {
                t.question
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(42)
                    .collect()
            })
            .unwrap_or("Новый диалог".into())
    }
}
#[test]
fn legacy_explanation_stays_out_of_reasoning() {
    let turn: Turn = serde_json::from_value(serde_json::json!({
        "question":"Q", "answer":"A", "profile":null, "elapsed_ms":700,
        "explanation":"Старое пояснение"
    })).unwrap();
    assert!(turn.reasoning.is_empty());
    let saved = serde_json::to_value(turn).unwrap();
    assert_eq!(saved["explanation"], "Старое пояснение");
    assert!(saved.get("reasoning").is_none());
}

#[test]
fn token_counts_survive_old_and_new_history() {
    let mut turn: Turn = serde_json::from_value(serde_json::json!({
        "question":"Тест", "answer":"Ответ", "profile":null, "elapsed_ms":700, "tokens":345
    })).unwrap();
    assert_eq!(turn.usage.total, Some(345));
    assert_eq!(turn.usage.reasoning, None);
    turn.usage.reasoning = Some(332);
    turn.reasoning = "Пояснение".into();
    turn.reasoning_ms = Some(1500);
    let saved = serde_json::to_value(&turn).unwrap();
    assert_eq!(saved["tokens"], 345);
    assert_eq!(saved["reasoning_tokens"], 332);
    let restored = serde_json::from_value::<Turn>(saved).unwrap();
    assert_eq!(restored.usage, turn.usage);
    assert_eq!(restored.reasoning, turn.reasoning);
    assert_eq!(restored.reasoning_ms, turn.reasoning_ms);
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub enum CloseMode {
    #[default]
    Tray,
    Exit,
    KeepAvatar,
}
impl CloseMode {
    pub const ALL: [Self; 3] = [Self::Tray, Self::Exit, Self::KeepAvatar];
}

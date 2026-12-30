use super::*;
#[derive(Serialize, Deserialize)]
pub enum SpeechCommand {
    Configure(Voice),
    Start(Voice, Option<Speaker>),
    Push(String),
    Finish(String),
    Cancel,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Speaker {
    pub session: (u32, u16),
    pub actor: String,
}

use serde::{Deserialize, Serialize};

/// Per-turn totals. Older turns only stored generated tokens under "tokens".
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TokenUsage {
    #[serde(rename = "tokens", skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(rename = "reasoning_tokens", skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_requests: Option<u64>,
}

impl TokenUsage {
    pub fn add(&mut self, next: Self) {
        let previous = self.model_requests.unwrap_or(0);
        // A missing measurement in any call makes that turn's sum unknown.
        let sum = |a: Option<u64>, b| {
            if previous == 0 { b } else { a.zip(b).map(|(x, y)| x.saturating_add(y)) }
        };
        self.total = sum(self.total, next.total);
        self.reasoning = sum(self.reasoning, next.reasoning);
        self.input_tokens = sum(self.input_tokens, next.input_tokens);
        self.cached_tokens = sum(self.cached_tokens, next.cached_tokens);
        self.context_tokens = next.context_tokens.or_else(|| {
            Some(next.input_tokens?.saturating_add(next.total?))
        });
        self.model_requests = Some(previous + 1);
    }
}

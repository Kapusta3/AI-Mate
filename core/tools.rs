use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolSet {
    pub functions: Vec<Value>,
    pub native_web: bool,
    pub compact: bool,
}
impl ToolSet {
    pub fn enabled(&self) -> bool {
        self.native_web || !self.functions.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolOutput {
    pub success: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

pub type Caller<'a> = dyn FnMut(&str, Value) -> Result<ToolOutput, String> + 'a;
pub const LIMIT: usize = 12;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningMode {
    Inherit,
    Disabled,
    Enabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    None,
    Minimal,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "style", rename_all = "snake_case")]
pub enum ReasoningWireStyle {
    ModelSwitch {
        non_reasoning_model: String,
        reasoning_model: String,
    },
    ThinkingTypeObject,
    EnableThinkingBool,
    OpenAiResponsesEffort,
    OpenAiChatEffort,
    GeminiThinkingBudget,
    CustomPatch {
        disabled_patch: Value,
        enabled_patch: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasoningConfig {
    pub mode: ReasoningMode,
    pub effort: Option<ReasoningEffort>,
    pub budget_tokens: Option<u32>,
    /// 是否单独发送思考过程的增量事件。
    pub expose_reasoning_stream: bool,
    pub wire_style: ReasoningWireStyle,
}

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{geometry::BoundingBox, reasoning::ReasoningMode};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationItem {
    /// 批次内唯一，流式事件按此 ID 回填。
    pub item_id: String,
    pub source_text: String,
    pub group_id: Option<String>,
    pub prev_item_id: Option<String>,
    pub next_item_id: Option<String>,
    pub region: Option<BoundingBox>,
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlossaryTerm {
    pub source: String,
    pub target: String,
    pub case_sensitive: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedKeyword {
    pub term: String,
    pub suggested_target: Option<String>,
    pub category: Option<String>,
    pub confidence: f32,
    pub linked_item_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextMemoryEntry {
    pub item_id: String,
    pub source_text: String,
    pub translated_text: String,
    pub timestamp_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TranslationContext {
    pub session_id: Option<String>,
    pub domain_hint: Option<String>,
    pub surrounding_summary: Option<String>,
    pub glossary: Vec<GlossaryTerm>,
    pub extracted_keywords: Vec<ExtractedKeyword>,
    pub recent_memory: Vec<ContextMemoryEntry>,
    pub remote_previous_response_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchExecutionMode {
    SinglePromptPacked,
    ParallelChunks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatchPolicy {
    pub execution_mode: BatchExecutionMode,
    pub max_items_per_chunk: usize,
    pub max_chars_per_chunk: usize,
    pub max_concurrency: usize,
    pub enable_keyword_prepass: bool,
}

impl Default for BatchPolicy {
    fn default() -> Self {
        Self {
            execution_mode: BatchExecutionMode::SinglePromptPacked,
            max_items_per_chunk: 32,
            max_chars_per_chunk: 8_000,
            max_concurrency: 3,
            enable_keyword_prepass: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranslationBatchRequest {
    pub request_id: String,
    pub agent_profile_id: String,
    pub source_lang: Option<String>,
    pub target_lang: String,
    pub items: Vec<TranslationItem>,
    pub context: TranslationContext,
    pub batch_policy: BatchPolicy,
    pub reasoning_override: Option<ReasoningMode>,
}

impl TranslationBatchRequest {
    /// 自动检测源语言，单条请求复用 request_id 作为 item_id。
    pub fn single(
        request_id: impl Into<String>,
        agent_profile_id: impl Into<String>,
        source_text: impl Into<String>,
        target_lang: impl Into<String>,
    ) -> Self {
        let request_id = request_id.into();
        let item = TranslationItem {
            item_id: request_id.clone(),
            source_text: source_text.into(),
            group_id: None,
            prev_item_id: None,
            next_item_id: None,
            region: None,
            metadata: BTreeMap::new(),
        };
        Self {
            request_id,
            agent_profile_id: agent_profile_id.into(),
            source_lang: None,
            target_lang: target_lang.into(),
            items: vec![item],
            context: TranslationContext::default(),
            batch_policy: BatchPolicy::default(),
            reasoning_override: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum TranslationEvent {
    Started {
        request_id: String,
        transport_used: String,
    },
    KeywordsExtracted {
        request_id: String,
        keywords: Vec<ExtractedKeyword>,
    },
    /// 收到实际推理内容但不公开正文时，仅发送一次状态通知。
    ReasoningStarted {
        request_id: String,
        item_id: Option<String>,
    },
    ReasoningDelta {
        request_id: String,
        item_id: Option<String>,
        delta: String,
    },
    ItemDelta {
        request_id: String,
        item_id: String,
        delta: String,
    },
    ItemFinished {
        request_id: String,
        item_id: String,
        translated_text: String,
    },
    BatchFinished {
        request_id: String,
        remote_response_id: Option<String>,
        prompt_tokens: Option<u32>,
        completion_tokens: Option<u32>,
    },
    Error {
        request_id: String,
        item_id: Option<String>,
        message: String,
        retryable: bool,
    },
}

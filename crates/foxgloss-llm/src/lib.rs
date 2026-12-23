//! 翻译与模型连接测试。每个引擎使用一份配置快照，复用同一批 HTTP 和 WS 连接。
//!
//! 通过 [LlmEngine::new] 传入 AppConfig 和 SecretStore。调用方从 Agent 复制默认
//! BatchPolicy 到请求，单次请求可以改写。单条输入直接返回译文，多个条目按
//! NDJSON 输出，每行包含 item_id 和 translated_text。
//!
//! 并发 Responses WS 使用 stream_id 区分分块。只支持顺序响应的服务可将
//! max_concurrency 设为 1。只有一个分块时，BatchFinished 才携带可续用的响应 ID。
pub mod catalog;
mod engine;
mod error;
mod frame;
mod http;
mod output;
mod request;
mod ws;

use std::time::Duration;

use async_trait::async_trait;
use foxgloss_core::translation::{
    ExtractedKeyword, TranslationBatchRequest, TranslationContext, TranslationEvent,
    TranslationItem,
};
use tokio::sync::mpsc;

pub use engine::LlmEngine;
pub use error::LlmError;
pub use tokio_util::sync::CancellationToken;

#[async_trait]
pub trait KeywordExtractor: Send + Sync {
    async fn extract(
        &self,
        items: &[TranslationItem],
        context: &TranslationContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ExtractedKeyword>, LlmError>;
}

#[derive(Default)]
pub struct NoopKeywordExtractor;

#[async_trait]
impl KeywordExtractor for NoopKeywordExtractor {
    async fn extract(
        &self,
        _: &[TranslationItem],
        _: &TranslationContext,
        cancel: CancellationToken,
    ) -> Result<Vec<ExtractedKeyword>, LlmError> {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        Ok(Vec::new())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionTest {
    pub transport_used: String,
    /// 从发起测试到收到首个非空文本增量的时间，包含建连时间。
    pub ttft: Duration,
}

#[async_trait]
pub trait TranslationEngine: Send + Sync {
    /// 发送端有流量限制，调用方应同时读取事件。取消请求将中止网络读写并返回
    /// [LlmError::Cancelled]。协议切换时会再次发送 Started。
    async fn translate_batch_stream(
        &self,
        request: TranslationBatchRequest,
        sink: mpsc::Sender<TranslationEvent>,
        cancel: CancellationToken,
    ) -> Result<(), LlmError>;

    /// 预热启用了 enable_warmup 的 WS 配置。GenericJson 会完成升级并发送初始化帧。
    async fn warmup(&self, agent_profile_id: &str) -> Result<(), LlmError>;

    /// 仅测试指定模型，使用该模型配置的协议策略。
    async fn test_model_connection(
        &self,
        model_profile_id: &str,
        cancel: CancellationToken,
    ) -> Result<ConnectionTest, LlmError>;
}

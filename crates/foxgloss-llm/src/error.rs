use foxgloss_core::secrets::SecretError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LlmError {
    #[error("缺少配置，{0}")]
    MissingConfig(String),
    #[error("配置错误，{0}")]
    InvalidConfig(String),
    #[error("未找到密钥，{0}")]
    MissingSecret(String),
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error("网络请求失败，{0}")]
    Network(String),
    #[error("等待{0}超时")]
    Timeout(&'static str),
    #[error("HTTP 请求失败，状态码 {0}")]
    HttpStatus(u16),
    #[error("WebSocket 握手失败，{0}")]
    WsHandshake(String),
    #[error("HTTP/2 流错误，{0}")]
    Http2(String),
    #[error("协议错误，{0}")]
    Protocol(String),
    #[error("服务端返回错误，{0}")]
    Remote(String),
    #[error("服务端取消了生成")]
    GenerationCancelled,
    #[error("生成中断，{0}")]
    GenerationInterrupted(String),
    #[error("解析响应失败，{0}")]
    Parse(String),
    #[error("已取消翻译")]
    Cancelled,
    #[error("翻译事件接收端已关闭")]
    ReceiverClosed,
}

impl LlmError {
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Network(_)
                | Self::Timeout(_)
                | Self::WsHandshake(_)
                | Self::Http2(_)
                | Self::HttpStatus(408 | 429 | 500..=599)
        )
    }
}

impl From<serde_json::Error> for LlmError {
    fn from(err: serde_json::Error) -> Self {
        Self::Parse(err.to_string())
    }
}

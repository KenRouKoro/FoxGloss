use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    AutoWsThenHttp,
    WebSocketOnly,
    HttpSseOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HttpVersionPolicy {
    Auto,
    Http2Only,
    ForceHttp1_1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpCompatConfig {
    pub version: HttpVersionPolicy,
    /// Auto 模式下，HTTP/2 流失败后改用 HTTP/1.1 重试。
    pub fallback_to_http1_1: bool,
    pub proxy_url: Option<String>,
    pub connect_timeout_ms: u64,
    pub first_byte_timeout_ms: u64,
}

impl Default for HttpCompatConfig {
    fn default() -> Self {
        Self {
            version: HttpVersionPolicy::Auto,
            fallback_to_http1_1: true,
            proxy_url: None,
            connect_timeout_ms: 10_000,
            first_byte_timeout_ms: 30_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebSocketConfig {
    pub endpoint: String,
    pub protocol_preset: WsProtocolPreset,
    /// 鉴权信息由发送端从密钥库读取。
    pub extra_headers: Vec<(String, String)>,
    pub subprotocols: Vec<String>,
    pub heartbeat_interval_secs: u64,
    pub idle_disconnect_secs: u64,
    pub enable_warmup: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsProtocolPreset {
    OpenAiResponses {
        #[serde(default)]
        store: bool,
    },
    GenericJson {
        handshake_payload: Option<Value>,
        request_template: Value,
        delta_text_path: String,
        delta_reasoning_path: Option<String>,
        done_match_path: String,
        done_match_value: Value,
        error_path: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportConfig {
    pub mode: TransportMode,
    pub ws: Option<WebSocketConfig>,
    pub http_endpoint: Option<String>,
    #[serde(default)]
    pub http_compat: HttpCompatConfig,
}

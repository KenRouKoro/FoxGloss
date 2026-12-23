mod batch;
mod catalog;
mod http2;
mod sse;
mod websocket;

use std::{sync::Arc, time::Duration};

use foxgloss_core::{
    config::{AgentProfile, AppConfig, ModelProfile, ProviderKind},
    reasoning::{ReasoningConfig, ReasoningEffort, ReasoningMode, ReasoningWireStyle},
    secrets::{MemorySecretStore, SecretStore},
    translation::{TranslationBatchRequest as Batch, TranslationEvent as Event},
    transport::{TransportConfig, TransportMode, WebSocketConfig, WsProtocolPreset},
};
use foxgloss_llm::{CancellationToken, LlmEngine, LlmError, TranslationEngine};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
    sync::mpsc,
    time::timeout,
};

const LIMIT: Duration = Duration::from_secs(8);

async fn listen() -> TcpListener {
    TcpListener::bind("127.0.0.1:0").await.unwrap()
}

fn config(server: &TcpListener, provider: ProviderKind) -> AppConfig {
    let addr = server.local_addr().unwrap();
    AppConfig {
        model_profiles: vec![ModelProfile {
            id: "main".into(),
            name: "main".into(),
            provider,
            model: "base".into(),
            secret_ref: Some("secret".into()),
            supports_vision: false,
            fallback_model_ids: vec![],
            transport: TransportConfig {
                mode: TransportMode::HttpSseOnly,
                http_endpoint: Some(format!("http://{addr}/v1/test")),
                http_compat: Default::default(),
                ws: Some(WebSocketConfig {
                    endpoint: format!("ws://{addr}/v1/responses"),
                    protocol_preset: WsProtocolPreset::OpenAiResponses { store: false },
                    extra_headers: vec![],
                    subprotocols: vec![],
                    heartbeat_interval_secs: 30,
                    idle_disconnect_secs: 120,
                    enable_warmup: true,
                }),
            },
            reasoning: ReasoningConfig {
                mode: ReasoningMode::Enabled,
                effort: Some(ReasoningEffort::High),
                budget_tokens: Some(128),
                expose_reasoning_stream: true,
                wire_style: ReasoningWireStyle::OpenAiChatEffort,
            },
        }],
        agent_profiles: vec![AgentProfile {
            id: "office".into(),
            name: "Office".into(),
            model_profile_id: "main".into(),
            prompt_template: "专业翻译 {{source_lang}} -> {{target_lang}}".into(),
            reasoning_override: None,
            glossary: vec![],
            batch_policy: Default::default(),
        }],
        ..Default::default()
    }
}

fn engine(config: AppConfig) -> LlmEngine {
    let store = MemorySecretStore::default();
    store.set("secret", "abc/123").unwrap();
    LlmEngine::new(config, Arc::new(store))
}

fn single() -> Batch {
    Batch::single("r", "office", "Save", "zh")
}

async fn collect(engine: &LlmEngine, request: Batch) -> (Result<(), LlmError>, Vec<Event>) {
    let (tx, mut rx) = mpsc::channel(2);
    let run = engine.translate_batch_stream(request, tx, CancellationToken::new());
    let receive = async {
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    };
    timeout(LIMIT, async { tokio::join!(run, receive) })
        .await
        .unwrap()
}

async fn translate(engine: &LlmEngine, request: Batch) -> Vec<Event> {
    let (result, events) = collect(engine, request).await;
    result.unwrap();
    events
}

async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> (String, Value) {
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
    }
    let len = headers
        .to_lowercase()
        .lines()
        .find_map(|line| {
            line.strip_prefix("content-length: ")
                .map(|n| n.parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).await.unwrap();
    (
        headers,
        if len == 0 {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        },
    )
}

async fn reply(stream: &mut (impl AsyncWrite + Unpin), status: u16, body: &str) {
    let header = format!(
        "HTTP/1.1 {status} Test\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await.unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
}

async fn serve(server: &TcpListener, status: u16, body: &str) -> (String, Value) {
    let (mut tcp, _) = server.accept().await.unwrap();
    let request = read_request(&mut tcp).await;
    reply(&mut tcp, status, body).await;
    request
}

fn chat(text: &str) -> String {
    format!(
        "data: {}\n\n",
        json!({"choices":[{"delta":{"content":text}}]})
    )
}

fn completed(text: &str) -> String {
    format!("{}data: [DONE]\n\n", chat(text))
}

fn assert_stream(events: &[Event], transport: &str) {
    assert!(
        matches!(&events[0],Event::Started{request_id,transport_used} if request_id=="r" && transport_used==transport)
    );
    assert!(
        matches!(&events[1],Event::ReasoningDelta{item_id:Some(id),delta,..} if id=="r" && delta=="思考")
    );
    assert!(matches!(&events[2],Event::ItemDelta{item_id,delta,..} if item_id=="r" && delta=="存"));
    assert!(matches!(&events[3],Event::ItemDelta{item_id,delta,..} if item_id=="r" && delta=="储"));
    assert!(
        matches!(&events[4],Event::ItemFinished{item_id,translated_text,..} if item_id=="r" && translated_text=="存储")
    );
    assert!(matches!(&events[5], Event::BatchFinished { .. }));
    assert_eq!(events.len(), 6);
}

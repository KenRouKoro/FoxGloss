use std::{sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use foxgloss_core::{
    config::{ModelProfile, OcrSettings, ProviderKind},
    ocr::{HttpOcrPayloadMode, OcrProfile, OcrProviderConfig},
    reasoning::{ReasoningConfig, ReasoningMode, ReasoningWireStyle},
    secrets::{MemorySecretStore, SecretStore},
    transport::{HttpCompatConfig, HttpVersionPolicy, TransportConfig, TransportMode},
};
use foxgloss_ocr::*;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

struct Request {
    head: String,
    body: Vec<u8>,
}

impl Request {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

async fn server(status: u16, data: Value) -> (String, JoinHandle<Request>) {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/ocr", socket.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (stream, _) = socket.accept().await.unwrap();
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        while !head.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut head).await.unwrap(), 0);
        }
        let length = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        let mut body = vec![0; length];
        reader.read_exact(&mut body).await.unwrap();
        let json = data.to_string();
        let response = format!(
            "HTTP/1.1 {status} Mock\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{json}",
            json.len()
        );
        reader
            .get_mut()
            .write_all(response.as_bytes())
            .await
            .unwrap();
        Request { head, body }
    });
    (url, task)
}

fn region() -> CaptureRegion {
    CaptureRegion {
        image_rgba: vec![33; 100 * 60 * 4],
        width: 100,
        height: 60,
        screen_origin_px: (-800, 70),
        scale_factor: 2.0,
    }
}

fn compat() -> HttpCompatConfig {
    HttpCompatConfig {
        version: HttpVersionPolicy::ForceHttp1_1,
        first_byte_timeout_ms: 3000,
        ..Default::default()
    }
}

fn generic(endpoint: String) -> OcrProviderConfig {
    OcrProviderConfig::GenericHttp {
        endpoint,
        method: "POST".into(),
        headers: vec![],
        secret_ref: None,
        payload_mode: HttpOcrPayloadMode::Base64Json,
        body_template: None,
        text_json_path: "$.data.text".into(),
        bbox_json_path: None,
        http_compat: compat(),
    }
}

fn secrets() -> Arc<MemorySecretStore> {
    let store = Arc::new(MemorySecretStore::default());
    store.set("vision-key", "test+value").unwrap();
    store
}

fn profile(id: &str, provider: OcrProviderConfig) -> OcrProfile {
    OcrProfile {
        id: id.into(),
        name: format!("source {id}"),
        enabled: true,
        provider,
    }
}

fn model(provider: ProviderKind, endpoint: String) -> ModelProfile {
    ModelProfile {
        id: "vlm".into(),
        name: "vision".into(),
        provider,
        model: "image-model".into(),
        secret_ref: Some("vision-key".into()),
        supports_vision: true,
        transport: TransportConfig {
            mode: TransportMode::AutoWsThenHttp,
            http_endpoint: Some(endpoint),
            ws: None,
            http_compat: compat(),
        },
        reasoning: ReasoningConfig {
            mode: ReasoningMode::Inherit,
            effort: None,
            budget_tokens: None,
            expose_reasoning_stream: false,
            wire_style: ReasoningWireStyle::OpenAiResponsesEffort,
        },
        fallback_model_ids: vec![],
    }
}

fn opts() -> OcrOptions {
    OcrOptions {
        language_tag: Some("ja-JP".into()),
        include_bboxes: true,
    }
}

#[tokio::test]
async fn generic_json_uses_template_credentials_and_array_paths() {
    let (endpoint, request) = server(
        200,
        json!({"lines":[
            {"text":"first","bbox":{"x":2,"y":3,"width":50,"height":11}},
            {"text":"second","bbox":[5,17,56,12]}
        ]}),
    )
    .await;
    let config = OcrProviderConfig::GenericHttp {
        endpoint: format!("{endpoint}?key={{{{api_key}}}}"),
        method: "put".into(),
        headers: vec![
            ("X-API-Key".into(), "{{api_key}}".into()),
            ("X-Method".into(), "ocr".into()),
        ],
        secret_ref: Some("vision-key".into()),
        payload_mode: HttpOcrPayloadMode::Base64Json,
        body_template: Some(
            r#"{"data":{"img":"data:{{mime}};base64,{{image_base64}}","lang":"{{language}}"}}"#
                .into(),
        ),
        text_json_path: "$.lines[*].text".into(),
        bbox_json_path: Some("$.lines[*].bbox".into()),
        http_compat: compat(),
    };
    let source = GenericHttpOcr::new("json", &config, secrets()).unwrap();
    let doc = source
        .recognize(&region(), &opts(), CancellationToken::new())
        .await
        .unwrap();
    let req = request.await.unwrap();
    assert!(
        req.head
            .starts_with("PUT /ocr?key=test%2Bvalue HTTP/1.1\r\n")
    );
    assert!(req.head.contains("x-api-key: test+value"));
    assert!(req.head.contains("x-method: ocr"));
    assert!(!req.head.contains("authorization:"));
    let json = req.json();
    assert_eq!(json["data"]["lang"], "ja-JP");
    assert_eq!(
        json["data"]["img"],
        format!(
            "data:image/png;base64,{}",
            STANDARD.encode(encode_png(&region()).unwrap())
        )
    );
    assert_eq!(doc.full_text, "first\nsecond");
    assert_eq!(doc.lines[1].bbox.unwrap().width, 56.);
    assert_eq!(doc.blocks.len(), 1);
    assert_eq!(doc.blocks[0].bbox.unwrap().height, 26.);
}

#[tokio::test]
async fn multipart_sends_png_and_extra_fields_over_http11() {
    let (endpoint, request) = server(200, json!({"data":{"text":"alpha\nbeta"}})).await;
    let mut config = generic(endpoint);
    if let OcrProviderConfig::GenericHttp {
        secret_ref,
        payload_mode,
        body_template,
        ..
    } = &mut config
    {
        *secret_ref = Some("vision-key".into());
        *payload_mode = HttpOcrPayloadMode::MultipartForm;
        *body_template = Some(r#"{"locale":"{{language}}","format":"{{mime}}"}"#.into());
    }
    let source = GenericHttpOcr::new("upload", &config, secrets()).unwrap();
    let doc = source
        .recognize(&region(), &opts(), CancellationToken::new())
        .await
        .unwrap();
    let req = request.await.unwrap();
    assert!(req.head.starts_with("POST /ocr HTTP/1.1\r\n"));
    assert!(req.head.contains("multipart/form-data; boundary="));
    assert!(req.head.contains("authorization: Bearer test+value"));
    let png = encode_png(&region()).unwrap();
    assert!(req.body.windows(png.len()).any(|w| w == png));
    let form = String::from_utf8_lossy(&req.body);
    assert!(form.contains("name=\"image\"; filename=\"screenshot.png\""));
    assert!(form.contains("name=\"locale\"\r\n\r\nja-JP"));
    assert!(form.contains("name=\"format\"\r\n\r\nimage/png"));
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.full_text, "alpha\nbeta");
}

#[tokio::test]
async fn responses_via_registry_ignores_reasoning_and_preserves_layout() {
    let (endpoint, request) = server(
        200,
        json!({"output":[
            {"type":"reasoning","summary":[]},
            {"type":"message","content":[{"type":"output_text","text":"Hello\n世界"}]}
        ]}),
    )
    .await;
    let settings = OcrSettings {
        profiles: vec![profile(
            "responses",
            OcrProviderConfig::VisionLlm {
                model_profile_id: "vlm".into(),
                prompt_override: Some("保留标点".into()),
                request_bbox_json: false,
            },
        )],
        default_profile_id: "responses".into(),
        fallback_chain: vec![],
    };
    let registry = OcrRegistry::new(
        &settings,
        &[model(ProviderKind::OpenAiResponses, endpoint)],
        secrets(),
    )
    .unwrap();
    let doc = registry
        .recognize(&region(), &opts(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(doc.full_text, "Hello\n世界");
    assert!(doc.lines.iter().all(|l| l.bbox.is_none()));
    let req = request.await.unwrap();
    assert!(req.head.starts_with("POST /ocr HTTP/1.1"));
    assert!(req.head.contains("authorization: Bearer test+value"));
    let json = req.json();
    assert_eq!(json["model"], "image-model");
    assert_eq!(json["store"], false);
    let parts = &json["input"][0]["content"];
    assert!(parts[0]["text"].as_str().unwrap().contains("保留标点"));
    assert_eq!(parts[1]["type"], "input_image");
    assert_eq!(
        parts[1]["image_url"],
        format!(
            "data:image/png;base64,{}",
            STANDARD.encode(encode_png(&region()).unwrap())
        )
    );
}

#[tokio::test]
async fn chat_and_compatible_parse_json_coordinates() {
    let rows = json!({"lines":[{"text":"Fox","bbox":[10,8,70,12]}]});
    for kind in [
        ProviderKind::OpenAiChatCompletions,
        ProviderKind::OpenAiCompatible,
        ProviderKind::Qwen,
    ] {
        let (endpoint, request) = server(
            200,
            json!({"choices":[{"message":{"content":format!("```json\n{rows}\n```")}}]}),
        )
        .await;
        let provider =
            VisionLlmOcr::new("chat", &model(kind, endpoint), secrets(), None, true).unwrap();
        let doc = provider
            .recognize(&region(), &opts(), CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(doc.lines[0].text, "Fox");
        assert_eq!(doc.lines[0].bbox.unwrap().x, 10.);
        assert_eq!(doc.blocks[0].bbox, doc.lines[0].bbox);
        let body = request.await.unwrap().json();
        let parts = &body["messages"][0]["content"];
        assert_eq!(parts[1]["type"], "image_url");
        assert!(
            parts[1]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert!(parts[0]["text"].as_str().unwrap().contains("100×60"));
    }
}

#[tokio::test]
async fn gemini_uses_model_url_header_and_inline_png() {
    let (url, request) = server(
        200,
        json!({"candidates":[{"content":{"parts":[
            {"thought":true,"text":"internal"},{"text":"a"},{"text":"b"}
        ]}}]}),
    )
    .await;
    let model = model(
        ProviderKind::Gemini,
        format!("{url}/{{{{model}}}}:generateContent"),
    );
    let provider = VisionLlmOcr::new("gemini", &model, secrets(), None, true).unwrap();
    let opts = OcrOptions {
        include_bboxes: false,
        ..opts()
    };
    let doc = provider
        .recognize(&region(), &opts, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(doc.full_text, "ab");
    let req = request.await.unwrap();
    assert!(
        req.head
            .starts_with("POST /ocr/image-model:generateContent HTTP/1.1")
    );
    assert!(req.head.contains("x-goog-api-key: test+value"));
    assert!(!req.head.contains("authorization:"));
    let body = req.json();
    let data = &body["contents"][0]["parts"][1]["inline_data"];
    assert_eq!(data["mime_type"], "image/png");
    assert_eq!(
        data["data"],
        STANDARD.encode(encode_png(&region()).unwrap())
    );
}

#[tokio::test]
async fn vision_reports_invalid_models_missing_keys_and_bad_json() {
    let (url, req) = server(200, json!({"output_text":"missing json"})).await;
    let mut model = model(ProviderKind::OpenAiResponses, url);
    model.supports_vision = false;
    assert!(VisionLlmOcr::new("bad", &model, secrets(), None, true).is_err());
    model.supports_vision = true;
    let store = secrets();
    let provider = VisionLlmOcr::new("good", &model, store.clone(), None, true).unwrap();
    store.delete("vision-key").unwrap();
    assert_eq!(
        provider.is_available(),
        Err(OcrUnavailableReason::MissingSecret("vision-key".into()))
    );
    store.set("vision-key", "new-key").unwrap();
    let error = provider
        .recognize(&region(), &opts(), CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(error, OcrError::InvalidResponse(_)));
    assert!(
        req.await
            .unwrap()
            .head
            .contains("authorization: Bearer new-key")
    );
}

#[tokio::test]
async fn registry_skips_unavailable_sources_and_retries_in_order() {
    let (first, failed) = server(503, json!({"message":"busy"})).await;
    let (last, success) = server(200, json!({"data":{"text":"done"}})).await;
    let mut disabled = profile("disabled", generic(last.clone()));
    disabled.enabled = false;
    let mut unavailable = generic(last.clone());
    if let OcrProviderConfig::GenericHttp { secret_ref, .. } = &mut unavailable {
        *secret_ref = Some("unknown".into());
    }
    let settings = OcrSettings {
        profiles: vec![
            profile("last", generic(last)),
            disabled,
            profile("first", generic(first)),
            profile("no_key", unavailable),
        ],
        default_profile_id: "first".into(),
        fallback_chain: vec!["disabled".into(), "no_key".into(), "last".into()],
    };
    let registry = OcrRegistry::new(&settings, &[], secrets()).unwrap();
    let states = registry.statuses();
    assert_eq!(states[0].id, "last");
    assert!(states[0].availability.is_ok());
    assert!(matches!(
        states[1].availability,
        Err(OcrError::Unavailable(OcrUnavailableReason::Disabled))
    ));
    assert!(matches!(
        states[3].availability,
        Err(OcrError::Unavailable(OcrUnavailableReason::MissingSecret(
            _
        )))
    ));
    let doc = registry
        .recognize(&region(), &opts(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(doc.provider_id, "last");
    assert_eq!(doc.full_text, "done");
    assert_eq!(failed.await.unwrap().json()["language"], "ja-JP");
    success.await.unwrap();
}

#[tokio::test]
async fn registry_direct_call_does_not_retry_and_all_errors_are_reported() {
    let (url, request) = server(200, json!({"wrong":"shape"})).await;
    let settings = OcrSettings {
        profiles: vec![
            profile(
                "bad",
                OcrProviderConfig::VisionLlm {
                    model_profile_id: "deleted".into(),
                    prompt_override: None,
                    request_bbox_json: false,
                },
            ),
            profile("invalid_response", generic(url)),
        ],
        default_profile_id: "bad".into(),
        fallback_chain: vec!["absent".into(), "invalid_response".into()],
    };
    let registry = OcrRegistry::new(&settings, &[], secrets()).unwrap();
    assert!(matches!(
        registry
            .recognize_with("bad", &region(), &opts(), CancellationToken::new())
            .await,
        Err(OcrError::InvalidConfig(_))
    ));
    let error = registry
        .recognize(&region(), &opts(), CancellationToken::new())
        .await
        .unwrap_err()
        .to_string();
    for s in [
        "bad",
        "deleted",
        "absent",
        "invalid_response",
        "$.data.text",
    ] {
        assert!(error.contains(s), "{error}");
    }
    request.await.unwrap();
}

#[tokio::test]
async fn cancellation_stops_active_upload_and_skips_the_next_source() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/ocr", listener.local_addr().unwrap());
    let settings = OcrSettings {
        profiles: vec![
            profile("wait", generic(url.clone())),
            profile("second", generic(url)),
        ],
        default_profile_id: "wait".into(),
        fallback_chain: vec!["second".into()],
    };
    let registry = OcrRegistry::new(&settings, &[], secrets()).unwrap();
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let task = tokio::spawn(async move { registry.recognize(&region(), &opts(), token).await });
    let (mut stream, _) = listener.accept().await.unwrap();
    stream.read_exact(&mut [0; 4]).await.unwrap();
    cancel.cancel();
    let result = tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Err(OcrError::Cancelled)));
}

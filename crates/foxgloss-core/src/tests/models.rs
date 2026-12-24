use std::fmt::Debug;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    geometry::{BoundingBox, CaptureRegion},
    ocr::*,
    overlay::{OverlayRenderPlan, OverlayTextEntry, ScreenshotTranslateMode},
    reasoning::*,
    translation::*,
    transport::*,
};

fn round_trip<T: Serialize + DeserializeOwned + Debug + PartialEq>(value: &T) -> Value {
    let json = serde_json::to_value(value).unwrap();
    let decoded: T = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(&decoded, value);
    json
}

#[test]
fn ocr_and_overlay_preserve_physical_coordinates_and_dpi() {
    let bbox = BoundingBox {
        x: 1.5,
        y: 0.0,
        width: 2.5,
        height: 2.0,
        quad: Some([(1.5, 0.5), (4.0, 0.0), (4.0, 1.5), (1.5, 2.0)]),
    };
    let doc = OcrDocument {
        provider_id: "paddle".into(),
        full_text: "文".into(),
        lines: vec![OcrLine {
            id: 11,
            text: "文".into(),
            confidence: Some(0.98),
            bbox: Some(bbox),
            detected_lang: Some("zh".into()),
        }],
        blocks: vec![OcrBlock {
            block_id: 9,
            text: "文".into(),
            line_ids: vec![11],
            bbox: None,
            reading_order: 1,
        }],
        elapsed_ms: 82,
    };
    let json = round_trip(&doc);
    assert_eq!(json["lines"][0]["bbox"]["quad"][0], json!([1.5, 0.5]));
    assert!(json["blocks"][0]["bbox"].is_null());
    let plan = OverlayRenderPlan {
        base_capture: CaptureRegion {
            image_rgba: vec![255; 4 * 2 * 4],
            width: 4,
            height: 2,
            screen_origin_px: (-2048, -30),
            scale_factor: 1.25,
        },
        entries: vec![OverlayTextEntry {
            item_id: doc.lines[0].item_id(),
            bbox,
            source_text: "文".into(),
            translated_text: "text".into(),
        }],
    };
    assert_eq!(
        round_trip(&plan)["base_capture"]["screen_origin_px"],
        json!([-2048, -30])
    );
    assert_eq!(
        round_trip(&ScreenshotTranslateMode::ImageOverlay),
        "image_overlay"
    );
}

#[test]
fn all_ocr_providers_have_distinct_kind_tags() {
    use OcrProviderConfig::*;
    let sources = [
        (
            "windows_media_ocr",
            WindowsMediaOcr {
                language_tag: Some("ja".into()),
            },
        ),
        (
            "windows_one_ocr_probe",
            WindowsOneOcrProbe {
                max_lines: Some(20),
            },
        ),
        (
            "paddle_ocr_onnx",
            PaddleOcrOnnx {
                model_dir: "models".into(),
                use_directml: true,
                preload: true,
                performance: crate::ocr::PaddlePerformance {
                    threads: Some(2),
                    region_batch_size: Some(4),
                    directml_memory_arena: false,
                    idle_timeout_secs: 0,
                },
            },
        ),
        (
            "vision_llm",
            VisionLlm {
                model_profile_id: "vision".into(),
                prompt_override: None,
                request_bbox_json: true,
            },
        ),
        (
            "generic_http",
            GenericHttp {
                endpoint: "https://example.org".into(),
                method: "POST".into(),
                headers: vec![("Accept".into(), "application/json".into())],
                secret_ref: Some("ocr".into()),
                payload_mode: HttpOcrPayloadMode::MultipartForm,
                body_template: None,
                text_json_path: "$.lines[*].text".into(),
                bbox_json_path: Some("$.boxes".into()),
                http_compat: HttpCompatConfig {
                    version: HttpVersionPolicy::ForceHttp1_1,
                    ..Default::default()
                },
            },
        ),
    ];
    for (kind, provider) in sources {
        assert_eq!(round_trip(&provider)["kind"], kind);
    }
    assert!(OcrOptions::default().include_bboxes);
    assert!(serde_json::from_value::<OcrProviderConfig>(json!({"kind":"unknown"})).is_err());
}

#[test]
fn ocr_unavailability_keeps_the_reason() {
    let reason = OcrUnavailableReason::MissingLanguagePack("ja-JP".into());
    let error = OcrError::from(reason.clone());
    assert!(matches!(error, OcrError::Unavailable(cause) if cause == reason));
}

#[test]
fn transports_keep_protocol_tags_paths_and_timeout_units() {
    let ws: WsProtocolPreset = serde_json::from_value(json!({"type":"open_ai_responses"})).unwrap();
    assert_eq!(ws, WsProtocolPreset::OpenAiResponses { store: false });
    let http = HttpCompatConfig::default();
    assert_eq!(http.version, HttpVersionPolicy::Auto);
    assert!(http.fallback_to_http1_1);
    assert_eq!(http.connect_timeout_ms, 10_000);
    assert_eq!(http.first_byte_timeout_ms, 30_000);
    assert_eq!(round_trip(&HttpVersionPolicy::Http2Only), "http2_only");
    assert_eq!(
        round_trip(&HttpVersionPolicy::ForceHttp1_1),
        "force_http1_1"
    );
    assert_eq!(round_trip(&TransportMode::HttpSseOnly), "http_sse_only");
    let config = TransportConfig {
        mode: TransportMode::WebSocketOnly,
        ws: Some(WebSocketConfig {
            endpoint: "wss://example.org/ws".into(),
            protocol_preset: WsProtocolPreset::GenericJson {
                handshake_payload: Some(json!({"init":true})),
                request_template: json!({"model":"{{model}}", "messages":"{{messages}}"}),
                delta_text_path: "$.text".into(),
                delta_reasoning_path: Some("$.think".into()),
                done_match_path: "$.done".into(),
                done_match_value: json!(true),
                error_path: Some("$.error".into()),
            },
            extra_headers: vec![],
            subprotocols: vec!["json".into()],
            heartbeat_interval_secs: 30,
            idle_disconnect_secs: 180,
            enable_warmup: true,
        }),
        http_endpoint: None,
        http_compat: http,
    };
    let json = round_trip(&config);
    assert_eq!(json["mode"], "web_socket_only");
    assert_eq!(json["ws"]["protocol_preset"]["type"], "generic_json");
}

#[test]
fn reasoning_preserves_explicit_none_and_custom_patches() {
    use ReasoningWireStyle::*;
    for (style, wire_style) in [
        (
            "model_switch",
            ModelSwitch {
                non_reasoning_model: "fast".into(),
                reasoning_model: "deep".into(),
            },
        ),
        ("thinking_type_object", ThinkingTypeObject),
        ("enable_thinking_bool", EnableThinkingBool),
        ("open_ai_responses_effort", OpenAiResponsesEffort),
        ("open_ai_chat_effort", OpenAiChatEffort),
        ("gemini_thinking_budget", GeminiThinkingBudget),
        (
            "custom_patch",
            CustomPatch {
                disabled_patch: json!({"thinking":false}),
                enabled_patch: json!({"thinking":{"budget":1024}}),
            },
        ),
    ] {
        let config = ReasoningConfig {
            mode: ReasoningMode::Disabled,
            effort: Some(ReasoningEffort::None),
            budget_tokens: None,
            expose_reasoning_stream: false,
            wire_style,
        };
        let json = round_trip(&config);
        assert_eq!(json["wire_style"]["style"], style);
        assert_eq!(json["effort"], "none");
        assert!(json["budget_tokens"].is_null());
    }
}

#[test]
fn single_is_an_ordinary_batch_with_one_item() {
    let request = TranslationBatchRequest::single("r1", "office", "Save", "zh-CN");
    assert_eq!(request.items.len(), 1);
    assert_eq!(request.items[0].item_id, "r1");
    assert_eq!(request.items[0].source_text, "Save");
    assert_eq!(request.agent_profile_id, "office");
    assert_eq!(request.source_lang, None);
    assert_eq!(request.target_lang, "zh-CN");
    assert_eq!(request.context, TranslationContext::default());
    assert_eq!(request.reasoning_override, None);
    assert!(!request.batch_policy.enable_keyword_prepass);
    assert_eq!(
        round_trip(&request)["batch_policy"]["execution_mode"],
        "single_prompt_packed"
    );
}

#[test]
fn batch_preserves_item_links_context_and_overrides() {
    let mut request = TranslationBatchRequest::single("r1", "office", "Open", "zh");
    let first = &mut request.items[0];
    first.item_id = "a".into();
    first.group_id = Some("page".into());
    first.next_item_id = Some("b".into());
    first.metadata.insert("window".into(), "editor".into());
    let second = TranslationItem {
        item_id: "b".into(),
        prev_item_id: Some("a".into()),
        next_item_id: None,
        source_text: "FoxGloss".into(),
        ..first.clone()
    };
    request.items.push(second);
    request.context = TranslationContext {
        session_id: Some("session".into()),
        domain_hint: Some("UI".into()),
        surrounding_summary: Some("File menu".into()),
        glossary: vec![GlossaryTerm {
            source: "Open".into(),
            target: "打开".into(),
            case_sensitive: true,
            note: None,
        }],
        extracted_keywords: vec![ExtractedKeyword {
            term: "FoxGloss".into(),
            suggested_target: None,
            category: Some("product_name".into()),
            confidence: 0.9,
            linked_item_ids: vec!["b".into()],
        }],
        recent_memory: vec![ContextMemoryEntry {
            item_id: "prior".into(),
            source_text: "File".into(),
            translated_text: "文件".into(),
            timestamp_ms: 1234,
        }],
        remote_previous_response_id: Some("resp".into()),
    };
    request.batch_policy.execution_mode = BatchExecutionMode::ParallelChunks;
    request.reasoning_override = Some(ReasoningMode::Enabled);
    let json = round_trip(&request);
    assert_eq!(json["items"][1]["prev_item_id"], "a");
    assert_eq!(
        json["context"]["extracted_keywords"][0]["linked_item_ids"],
        json!(["b"])
    );
    assert_eq!(json["batch_policy"]["execution_mode"], "parallel_chunks");
}

#[test]
fn all_stream_events_decode_with_separate_reasoning_and_translation() {
    for json in [
        json!({"event":"started","request_id":"r","transport_used":"ws"}),
        json!({"event":"keywords_extracted","request_id":"r","keywords":[]}),
        json!({"event":"reasoning_started","request_id":"r","item_id":null}),
        json!({"event":"reasoning_delta","request_id":"r","item_id":null,"delta":"思考"}),
        json!({"event":"item_delta","request_id":"r","item_id":"i","delta":"译"}),
        json!({"event":"item_finished","request_id":"r","item_id":"i","translated_text":"译文"}),
        json!({"event":"batch_finished","request_id":"r","remote_response_id":"next","prompt_tokens":3,"completion_tokens":5}),
        json!({"event":"error","request_id":"r","item_id":"i","message":"timeout","retryable":true}),
    ] {
        let event: TranslationEvent = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(round_trip(&event), json);
    }
    assert!(
        serde_json::from_value::<TranslationEvent>(json!({
            "event":"item_delta","request_id":"r","delta":"缺少条目"
        }))
        .is_err()
    );
}

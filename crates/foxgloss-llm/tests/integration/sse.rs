use super::*;

async fn capture(
    config: AppConfig,
    server: &TcpListener,
    request: Batch,
    sse: &str,
) -> (String, Value, Vec<Event>) {
    let engine = engine(config);
    let ((headers, body), events) = timeout(LIMIT, async {
        tokio::join!(serve(server, 200, sse), translate(&engine, request))
    })
    .await
    .unwrap();
    (headers, body, events)
}

#[tokio::test]
async fn seven_wire_styles_and_request_agent_model_priority() {
    use ReasoningWireStyle::*;
    let server = listen().await;
    for (style, path, on, off) in [
        (
            ModelSwitch {
                reasoning_model: "deep".into(),
                non_reasoning_model: "fast".into(),
            },
            "/model",
            json!("deep"),
            json!("fast"),
        ),
        (
            ThinkingTypeObject,
            "/thinking/type",
            json!("enabled"),
            json!("disabled"),
        ),
        (
            EnableThinkingBool,
            "/enable_thinking",
            json!(true),
            json!(false),
        ),
        (
            OpenAiResponsesEffort,
            "/reasoning/effort",
            json!("high"),
            json!("none"),
        ),
        (
            OpenAiChatEffort,
            "/reasoning_effort",
            json!("high"),
            json!("none"),
        ),
        (
            GeminiThinkingBudget,
            "/generationConfig/thinkingConfig/thinkingBudget",
            json!(128),
            json!(0),
        ),
        (
            CustomPatch {
                enabled_patch: json!({"options":{"budget":5}}),
                disabled_patch: json!({"options":{"budget":0}}),
            },
            "/options/budget",
            json!(5),
            json!(0),
        ),
    ] {
        let mut cfg = config(&server, ProviderKind::OpenAiCompatible);
        cfg.model_profiles[0].reasoning.wire_style = style;
        for (agent, request, expected) in [
            (None, None, &on),
            (Some(ReasoningMode::Disabled), None, &off),
            (
                Some(ReasoningMode::Disabled),
                Some(ReasoningMode::Enabled),
                &on,
            ),
        ] {
            cfg.agent_profiles[0].reasoning_override = agent;
            let mut batch = single();
            batch.reasoning_override = request;
            let (_, body, _) = capture(cfg.clone(), &server, batch, &completed("译文")).await;
            assert_eq!(body.pointer(path), Some(expected), "{body}");
        }
    }
}

#[tokio::test]
async fn chat_compatible_streams_and_usage() {
    let server = listen().await;
    let sse = concat!(
        ": ping\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"思考\",\"content\":\"存\"}}]}\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"储\"},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\n",
        "data: [DONE]\n\n"
    );
    for provider in [
        ProviderKind::OpenAiChatCompletions,
        ProviderKind::DeepSeek,
        ProviderKind::Qwen,
        ProviderKind::OpenAiCompatible,
    ] {
        let (headers, body, events) =
            capture(config(&server, provider), &server, single(), sse).await;
        assert!(
            headers
                .to_lowercase()
                .contains("authorization: bearer abc/123")
        );
        assert_eq!(body["messages"][1]["content"], "Save");
        assert_eq!(body["stream"], true);
        assert_stream(&events, "http1_sse");
        assert!(matches!(
            events[5],
            Event::BatchFinished {
                prompt_tokens: Some(5),
                completion_tokens: Some(2),
                ..
            }
        ));
    }
}

#[tokio::test]
async fn responses_continuation_summary_and_completion() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::OpenAiResponses);
    cfg.model_profiles[0].reasoning.wire_style = ReasoningWireStyle::OpenAiResponsesEffort;
    let mut batch = single();
    batch.context.remote_previous_response_id = Some("prior".into());
    let sse = concat!(
        "event: response.reasoning_summary_text.delta\ndata: {\"delta\":\"思考\"}\n\n",
        "data: {\"type\":\"response.output_text.delta\",\ndata: \"delta\":\"存\"}\n\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"储\"}\n\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp2\",\"usage\":{\"input_tokens\":3,\"output_tokens\":4}}}\n\n"
    );
    let (_, body, events) = capture(cfg, &server, batch, sse).await;
    assert_eq!(body["previous_response_id"], "prior");
    assert_eq!(body["input"][0]["content"], "Save");
    assert_eq!(body["reasoning"]["summary"], "auto");
    assert_eq!(body["store"], false);
    assert_stream(&events, "http1_sse");
    assert!(
        matches!(&events[5],Event::BatchFinished{remote_response_id:Some(id),prompt_tokens:Some(3),completion_tokens:Some(4),..} if id=="resp2")
    );
}

#[tokio::test]
async fn gemini_parts_budget_and_thought_visibility() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::Gemini);
    cfg.model_profiles[0].reasoning.wire_style = ReasoningWireStyle::GeminiThinkingBudget;
    cfg.model_profiles[0]
        .transport
        .http_endpoint
        .as_mut()
        .unwrap()
        .push_str("/{{model}}:streamGenerateContent");
    let sse = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"思考\",\"thought\":true},{\"text\":\"存\"}]}}]}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"储\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":7,\"candidatesTokenCount\":2}}\n\n"
    );
    let (headers, body, events) = capture(cfg.clone(), &server, single(), sse).await;
    assert!(headers.contains("/base:streamGenerateContent?alt=sse"));
    assert!(headers.contains("x-goog-api-key: abc/123"));
    assert_eq!(body["contents"][0]["parts"][0]["text"], "Save");
    assert_eq!(
        body["generationConfig"]["thinkingConfig"]["includeThoughts"],
        true
    );
    assert_stream(&events, "http1_sse");
    assert!(matches!(
        events[5],
        Event::BatchFinished {
            prompt_tokens: Some(7),
            completion_tokens: Some(2),
            ..
        }
    ));
    for (mode, expose) in [
        (ReasoningMode::Disabled, true),
        (ReasoningMode::Enabled, false),
        (ReasoningMode::Inherit, true),
    ] {
        cfg.model_profiles[0].reasoning.expose_reasoning_stream = expose;
        let mut batch = single();
        batch.reasoning_override = Some(mode);
        let (_, body, events) = capture(cfg.clone(), &server, batch, sse).await;
        if mode == ReasoningMode::Inherit {
            assert!(body.get("generationConfig").is_none());
        }
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::ReasoningDelta { .. }))
        );
        assert!(
            matches!(&events[4],Event::ItemFinished{translated_text,..} if translated_text=="存储")
        );
        assert!(matches!(events[1], Event::ReasoningStarted { .. }));
    }
}

#[tokio::test]
async fn inline_think_tags_are_split_across_frames_and_never_become_translation() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::OpenAiCompatible);
    let sse =
        chat(" \n<th") + &chat("ink>思") + &chat("考</th") + &chat("ink>\n") + &completed("译文");
    for show in [true, false] {
        cfg.model_profiles[0].reasoning.expose_reasoning_stream = show;
        let (_, _, events) = capture(cfg.clone(), &server, single(), &sse).await;
        let mut thoughts = String::new();
        let mut body = String::new();
        let mut notices = 0;
        for event in events {
            match event {
                Event::ReasoningStarted { .. } => notices += 1,
                Event::ReasoningDelta { delta, .. } => thoughts.push_str(&delta),
                Event::ItemDelta { delta, .. } => body.push_str(&delta),
                Event::ItemFinished {
                    translated_text, ..
                } => assert_eq!(translated_text, "译文"),
                _ => {}
            }
        }
        assert_eq!(body, "译文");
        assert_eq!(notices, usize::from(!show));
        assert_eq!(thoughts, if show { "思考" } else { "" });
    }
    for plain in ["<th", "  <title>标题", "正文 <think>示例</think>"] {
        let (_, _, events) = capture(cfg.clone(), &server, single(), &completed(plain)).await;
        assert!(matches!(&events[1], Event::ItemDelta { delta, .. } if delta == plain));
    }
}

#[tokio::test]
async fn hidden_think_field_only_notifies_once_for_nonempty_content() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::OpenAiCompatible);
    cfg.model_profiles[0].reasoning.expose_reasoning_stream = false;
    let thought = |text| {
        format!(
            "data: {}\n\n",
            json!({"choices":[{"delta":{"think":text}}]})
        )
    };
    let (_, _, events) = capture(
        cfg.clone(),
        &server,
        single(),
        &(thought(" ") + &completed("好")),
    )
    .await;
    assert!(matches!(events[1], Event::ItemDelta { .. }));
    let sse = thought("甲") + &thought("乙") + &completed("好");
    let (_, _, events) = capture(cfg, &server, single(), &sse).await;
    assert!(matches!(events[1], Event::ReasoningStarted { .. }));
    assert!(matches!(events[2], Event::ItemDelta { .. }));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, Event::ReasoningDelta { .. }))
    );
}

#[tokio::test]
async fn ttft_returns_on_first_token_before_stream_ends() {
    let server = listen().await;
    let engine = engine(config(&server, ProviderKind::OpenAiChatCompletions));
    let serve = async {
        let (mut tcp, _) = server.accept().await.unwrap();
        read_request(&mut tcp).await;
        tcp.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
        tcp.write_all(chat("OK").as_bytes()).await.unwrap();
        let mut buf = [0];
        assert_eq!(tcp.read(&mut buf).await.unwrap(), 0);
    };
    let (_, test) = timeout(LIMIT, async {
        tokio::join!(
            serve,
            engine.test_model_connection("main", CancellationToken::new())
        )
    })
    .await
    .unwrap();
    let test = test.unwrap();
    assert_eq!(test.transport_used, "http1_sse");
    assert!(test.ttft >= Duration::from_millis(20));
}

#[tokio::test]
async fn fallback_models_on_retryable_failure_only() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::DeepSeek);
    cfg.model_profiles[0].fallback_model_ids = vec!["backup".into()];
    let mut backup = cfg.model_profiles[0].clone();
    backup.id = "backup".into();
    backup.model = "second".into();
    cfg.model_profiles.push(backup);
    let engine = engine(cfg);
    let service = async {
        assert_eq!(serve(&server, 503, "").await.1["model"], "base");
        assert_eq!(
            serve(&server, 200, &completed("存储")).await.1["model"],
            "second"
        );
    };
    let (_, events) = timeout(LIMIT, async {
        tokio::join!(service, translate(&engine, single()))
    })
    .await
    .unwrap();
    assert_eq!(events.len(), 4);
    for (status, sse) in [
        (401, ""),
        (200, "data: {bad}\n\n"),
        (200, "data: {\"error\":{\"message\":\"bad\"}}\n\n"),
        (200, "data: [DONE]\n\n"),
    ] {
        let (_, (result, events)) =
            tokio::join!(serve(&server, status, sse), collect(&engine, single()));
        assert!(!result.unwrap_err().is_retryable());
        assert!(matches!(
            events.last(),
            Some(Event::Error {
                retryable: false,
                ..
            })
        ));
    }
}

#[tokio::test]
async fn connection_test_does_not_follow_the_model_chain() {
    let server = listen().await;
    let mut cfg = config(&server, ProviderKind::Qwen);
    cfg.model_profiles[0].fallback_model_ids = vec!["unavailable".into()];
    let engine = engine(cfg);
    let (_, result) = tokio::join!(
        serve(&server, 503, ""),
        engine.test_model_connection("main", CancellationToken::new())
    );
    assert!(matches!(result, Err(LlmError::HttpStatus(503))));
}

#[tokio::test]
async fn truncated_sse_is_not_a_completed_translation() {
    let server = listen().await;
    let engine = engine(config(&server, ProviderKind::DeepSeek));
    let sse = chat("尚未结束");
    let (_, (result, events)) = tokio::join!(serve(&server, 200, &sse), collect(&engine, single()));
    assert!(matches!(result, Err(LlmError::Protocol(_))));
    assert!(matches!(
        events.as_slice(),
        [
            Event::Started { .. },
            Event::ItemDelta { .. },
            Event::Error { .. }
        ]
    ));
}

#[tokio::test]
async fn distinguishes_missing_secrets_and_missing_profiles() {
    let server = listen().await;
    let cfg = config(&server, ProviderKind::Qwen);
    let engine = LlmEngine::new(cfg, Arc::new(MemorySecretStore::default()));
    assert!(matches!(
        collect(&engine, single()).await.0,
        Err(LlmError::MissingSecret(_))
    ));
    assert!(matches!(
        engine
            .test_model_connection("unknown", CancellationToken::new())
            .await,
        Err(LlmError::MissingConfig(_))
    ));
}

use super::*;
use foxgloss_core::translation::BatchExecutionMode;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    WebSocketStream, accept_async, accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};

type Socket = WebSocketStream<TcpStream>;

#[tokio::test]
async fn multiplexes_parallel_responses_on_one_socket() {
    let server = listen().await;
    let engine = engine(ws_config(&server));
    let mut request = single();
    request.batch_policy.execution_mode = BatchExecutionMode::ParallelChunks;
    request.batch_policy.max_items_per_chunk = 1;
    request.batch_policy.max_concurrency = 2;
    request
        .items
        .push(foxgloss_core::translation::TranslationItem {
            item_id: "two".into(),
            source_text: "Open".into(),
            ..request.items[0].clone()
        });
    let service = async {
        let mut socket = accept_async(server.accept().await.unwrap().0)
            .await
            .unwrap();
        let first = recv(&mut socket).await;
        let second = recv(&mut socket).await;
        assert_eq!(first["input"][0]["content"], "Save");
        assert_eq!(second["input"][0]["content"], "Open");
        let a = &first["stream_id"];
        let b = &second["stream_id"];
        assert_ne!(a, b);
        for (id, text) in [(b, "打"), (a, "保"), (b, "开"), (a, "存")] {
            push(
                &mut socket,
                json!({"type":"response.output_text.delta","stream_id":id,"delta":text}),
            )
            .await;
        }
        for id in [b, a] {
            push(&mut socket,json!({"type":"response.completed","stream_id":id,"response":{"id":id,"usage":{"input_tokens":3,"output_tokens":2}}})).await;
        }
    };
    let (_, events) = timeout(LIMIT, async {
        tokio::join!(service, translate(&engine, request))
    })
    .await
    .unwrap();
    assert!(
        matches!(&events[5],Event::ItemFinished{item_id,translated_text,..} if item_id=="two" && translated_text=="打开")
    );
    assert!(
        matches!(&events[6],Event::ItemFinished{item_id,translated_text,..} if item_id=="r" && translated_text=="保存")
    );
    assert!(matches!(
        events[7],
        Event::BatchFinished {
            remote_response_id: None,
            prompt_tokens: Some(6),
            completion_tokens: Some(4),
            ..
        }
    ));
}

#[tokio::test]
async fn cancelling_midstream_releases_socket_even_if_event_channel_is_full() {
    let server = listen().await;
    let engine = engine(ws_config(&server));
    let (tx, mut rx) = mpsc::channel(1);
    let cancel = CancellationToken::new();
    let run = engine.translate_batch_stream(single(), tx, cancel.clone());
    let service = async {
        let mut socket = accept_async(server.accept().await.unwrap().0)
            .await
            .unwrap();
        recv(&mut socket).await;
        push(
            &mut socket,
            json!({"type":"response.output_text.delta","delta":"存"}),
        )
        .await;
        assert!(matches!(rx.recv().await, Some(Event::Started { .. })));
        assert!(matches!(rx.recv().await, Some(Event::ItemDelta { .. })));
        for text in ["储", "！"] {
            push(
                &mut socket,
                json!({"type":"response.output_text.delta","delta":text}),
            )
            .await;
        }
        while rx.is_empty() {
            tokio::task::yield_now().await;
        }
        cancel.cancel();
        assert!(!matches!(socket.next().await, Some(Ok(_))));
    };
    let (_, result) = timeout(LIMIT, async { tokio::join!(service, run) })
        .await
        .unwrap();
    assert!(matches!(result, Err(LlmError::Cancelled)));
}

async fn recv(socket: &mut Socket) -> Value {
    let msg = socket.next().await.unwrap().unwrap();
    serde_json::from_str(msg.to_text().unwrap()).unwrap()
}

async fn push(socket: &mut Socket, value: Value) {
    socket
        .send(Message::Text(value.to_string().into()))
        .await
        .unwrap();
}

fn ws_config(server: &TcpListener) -> AppConfig {
    let mut cfg = config(server, ProviderKind::OpenAiResponses);
    cfg.model_profiles[0].transport.mode = TransportMode::WebSocketOnly;
    cfg.model_profiles[0].reasoning.wire_style = ReasoningWireStyle::OpenAiResponsesEffort;
    cfg
}

#[tokio::test]
async fn responses_warmup_reuse_and_continue_on_one_socket() {
    let server = listen().await;
    let engine = engine(ws_config(&server));
    let service = async {
        let mut socket = accept_async(server.accept().await.unwrap().0)
            .await
            .unwrap();
        let warm = recv(&mut socket).await;
        assert_eq!(warm["type"], "response.create");
        assert_eq!(warm["generate"], false);
        assert_eq!(warm["store"], false);
        push(
            &mut socket,
            json!({"type":"response.completed","response":{"id":"warm"}}),
        )
        .await;
        for id in ["warm", "prior"] {
            let request = recv(&mut socket).await;
            assert_eq!(request["previous_response_id"], id);
            assert_eq!(request["input"][0]["content"], "Save");
            assert!(request.get("generate").is_none());
            assert_eq!(request["reasoning"]["effort"], "high");
            push(
                &mut socket,
                json!({"type":"response.reasoning_text.delta","delta":"思考"}),
            )
            .await;
            for text in ["存", "储"] {
                push(
                    &mut socket,
                    json!({"type":"response.output_text.delta","delta":text}),
                )
                .await;
            }
            push(&mut socket,json!({"type":"response.completed","response":{"id":"prior","usage":{"input_tokens":4,"output_tokens":2}}})).await;
        }
    };
    let run = async {
        engine.warmup("office").await.unwrap();
        for id in [None, Some("prior".into())] {
            let mut request = single();
            request.context.remote_previous_response_id = id;
            let events = translate(&engine, request).await;
            assert_stream(&events, "ws");
            assert!(
                matches!(&events[5],Event::BatchFinished{remote_response_id:Some(id),prompt_tokens:Some(4),completion_tokens:Some(2),..} if id=="prior")
            );
        }
    };
    timeout(LIMIT, async { tokio::join!(service, run) })
        .await
        .unwrap();
}

fn generic(server: &TcpListener) -> AppConfig {
    let mut cfg = ws_config(server);
    let model = &mut cfg.model_profiles[0];
    model.provider = ProviderKind::Generic;
    model.reasoning.wire_style = ReasoningWireStyle::EnableThinkingBool;
    let ws = model.transport.ws.as_mut().unwrap();
    ws.endpoint.push_str("?key={{api_key}}");
    ws.extra_headers
        .push(("X-API-Key".into(), "{{api_key}}".into()));
    ws.protocol_preset = WsProtocolPreset::GenericJson {
        handshake_payload: Some(json!({"init":"{{model}}","token":"{{api_key}}"})),
        request_template: json!({
            "id":"test-{{request_id}}","system":"{{system}}","input":"{{messages}}",
            "params":"{{extra}}","model":"{{model}}",
        }),
        delta_text_path: "$.choices[0].delta.content".into(),
        delta_reasoning_path: Some("$.choices[0].thought".into()),
        done_match_path: "$.status".into(),
        done_match_value: json!("done"),
        error_path: Some("$.err".into()),
    };
    cfg
}

#[tokio::test]
async fn generic_handshake_subprotocol_headers_templates_and_paths() {
    let server = listen().await;
    let mut cfg = generic(&server);
    cfg.model_profiles[0]
        .transport
        .ws
        .as_mut()
        .unwrap()
        .subprotocols = vec!["json".into(), "v2".into()];
    let engine = engine(cfg);
    let service = async {
        let tcp = server.accept().await.unwrap().0;
        let mut socket = accept_hdr_async(tcp, |req: &Request, mut response: Response| {
            assert_eq!(req.uri().query(), Some("key=abc%2F123"));
            assert_eq!(req.headers()["x-api-key"], "abc/123");
            assert_eq!(req.headers()["sec-websocket-protocol"], "json, v2");
            response
                .headers_mut()
                .insert("sec-websocket-protocol", "v2".parse().unwrap());
            Ok(response)
        })
        .await
        .unwrap();
        assert_eq!(
            recv(&mut socket).await,
            json!({"init":"base","token":"abc/123"})
        );
        let data = recv(&mut socket).await;
        assert_eq!(data["id"], "test-r");
        assert_eq!(data["model"], "base");
        assert_eq!(data["input"][0]["content"], data["system"]);
        assert_eq!(data["input"][1]["content"], "{{api_key}}");
        assert_eq!(data["params"]["enable_thinking"], true);
        push(
            &mut socket,
            json!({"choices":[{"thought":"思考","delta":{"content":"存"}}]}),
        )
        .await;
        push(
            &mut socket,
            json!({"choices":[{"delta":{"content":"储"}}],"status":"done"}),
        )
        .await;
        recv(&mut socket).await;
        push(&mut socket, json!({"err":"invalid model"})).await;
    };
    let run = async {
        engine.warmup("office").await.unwrap();
        let mut request = single();
        request.items[0].source_text = "{{api_key}}".into();
        assert_stream(&translate(&engine, request).await, "ws");
        assert!(
            matches!(collect(&engine,single()).await.0,Err(LlmError::Remote(s)) if s=="invalid model")
        );
    };
    timeout(LIMIT, async { tokio::join!(service, run) })
        .await
        .unwrap();
}

#[tokio::test]
async fn heartbeat_and_idle_close_after_warmup() {
    let server = listen().await;
    let mut cfg = generic(&server);
    let ws = cfg.model_profiles[0].transport.ws.as_mut().unwrap();
    ws.heartbeat_interval_secs = 1;
    ws.idle_disconnect_secs = 2;
    let engine = engine(cfg);
    let service = async {
        let mut socket = accept_async(server.accept().await.unwrap().0)
            .await
            .unwrap();
        recv(&mut socket).await;
        push(&mut socket, json!({"status":"ready"})).await;
        assert!(socket.next().await.unwrap().unwrap().is_ping());
        socket.flush().await.unwrap();
        assert!(socket.next().await.unwrap().unwrap().is_close());
    };
    let (_, warm) = timeout(LIMIT, async {
        tokio::join!(service, engine.warmup("office"))
    })
    .await
    .unwrap();
    warm.unwrap();
}

#[tokio::test]
async fn post_upgrade_errors_do_not_start_an_http_request() {
    let server = listen().await;
    let mut cfg = ws_config(&server);
    cfg.model_profiles[0].transport.mode = TransportMode::AutoWsThenHttp;
    let engine = engine(cfg);
    let service = async {
        let mut socket = accept_async(server.accept().await.unwrap().0)
            .await
            .unwrap();
        recv(&mut socket).await;
        push(
            &mut socket,
            json!({"type":"response.failed","response":{"error":{"message":"denied"}}}),
        )
        .await;
    };
    let (_, (result, events)) = timeout(LIMIT, async {
        tokio::join!(service, collect(&engine, single()))
    })
    .await
    .unwrap();
    assert!(matches!(result,Err(LlmError::Remote(message)) if message=="denied"));
    assert!(
        matches!(events.as_slice(),[Event::Started{transport_used,..},Event::Error{..}] if transport_used=="ws")
    );
}

#[tokio::test]
async fn upgrade_rejections_fall_back_only_in_auto_mode() {
    for status in [426, 400, 502] {
        for mode in [TransportMode::AutoWsThenHttp, TransportMode::WebSocketOnly] {
            let server = listen().await;
            let mut cfg = ws_config(&server);
            let model = &mut cfg.model_profiles[0];
            model.provider = ProviderKind::OpenAiChatCompletions;
            model.transport.mode = mode;
            let engine = engine(cfg);
            let service = async {
                let (headers, _) = serve(&server, status, "").await;
                assert!(headers.to_lowercase().contains("upgrade: websocket"));
                if mode == TransportMode::AutoWsThenHttp {
                    assert!(
                        serve(&server, 200, &completed("存储"))
                            .await
                            .0
                            .starts_with("POST ")
                    );
                }
            };
            let (_, (result, events)) = timeout(LIMIT, async {
                tokio::join!(service, collect(&engine, single()))
            })
            .await
            .unwrap();
            if mode == TransportMode::WebSocketOnly {
                assert!(matches!(result, Err(LlmError::WsHandshake(_))));
                assert!(matches!(events.as_slice(), [Event::Error { .. }]));
            } else {
                result.unwrap();
                assert!(
                    matches!(&events[0],Event::Started{transport_used,..} if transport_used=="http1_sse")
                );
            }
        }
    }
}

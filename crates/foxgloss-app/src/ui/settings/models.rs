use super::*;
use foxgloss_core::transport::HttpCompatConfig;

const PROVIDERS: &[(&str, &str)] = &[
    ("open_ai_responses", "OpenAI Responses"),
    ("open_ai_chat_completions", "OpenAI Chat Completions"),
    ("deep_seek", "DeepSeek"),
    ("qwen", "Qwen"),
    ("gemini", "Gemini"),
    ("open_ai_compatible", "OpenAI 兼容"),
    ("generic", "通用"),
];
const STYLES: &[(&str, &str)] = &[
    ("model_switch", "切换模型"),
    ("thinking_type_object", "ThinkingTypeObject"),
    ("enable_thinking_bool", "EnableThinkingBool"),
    ("open_ai_responses_effort", "OpenAI Responses Effort"),
    ("open_ai_chat_effort", "OpenAI Chat Effort"),
    ("gemini_thinking_budget", "Gemini Thinking Budget"),
    ("custom_patch", "自定义 JSON"),
];
pub(super) const HTTP: &[(&str, &str)] = &[
    ("auto", "自动协商"),
    ("http2_only", "仅 HTTP/2"),
    ("force_http1_1", "强制 HTTP/1.1"),
];
const MODES: &[(&str, &str)] = &[
    ("auto_ws_then_http", "优先 WebSocket，失败转 HTTP"),
    ("web_socket_only", "仅 WebSocket"),
    ("http_sse_only", "仅 HTTP SSE"),
];
const PRESET: &str = "/transport/ws/protocol_preset";
const STYLE: &str = "/reasoning/wire_style";

fn ws() -> Value {
    use foxgloss_core::transport::{WebSocketConfig, WsProtocolPreset};
    json!(WebSocketConfig {
        endpoint: String::new(),
        protocol_preset: WsProtocolPreset::OpenAiResponses { store: false },
        extra_headers: Vec::new(),
        subprotocols: Vec::new(),
        heartbeat_interval_secs: 30,
        idle_disconnect_secs: 120,
        enable_warmup: false
    })
}

fn new_model(id: &str) -> Value {
    use foxgloss_core::{
        reasoning::{ReasoningConfig, ReasoningMode, ReasoningWireStyle},
        transport::{TransportConfig, TransportMode},
    };
    json!(ModelProfile {
        id: id.into(),
        name: "新模型".into(),
        provider: ProviderKind::OpenAiResponses,
        model: String::new(),
        secret_ref: None,
        supports_vision: false,
        fallback_model_ids: Vec::new(),
        reasoning: ReasoningConfig {
            mode: ReasoningMode::Disabled,
            effort: None,
            budget_tokens: None,
            expose_reasoning_stream: false,
            wire_style: ReasoningWireStyle::OpenAiResponsesEffort
        },
        transport: TransportConfig {
            mode: TransportMode::HttpSseOnly,
            http_endpoint: None,
            ws: None,
            http_compat: HttpCompatConfig::default()
        }
    })
}

fn websocket(d: Draft) -> View {
    let preset = move || d.text("/transport/ws/protocol_preset/type");
    let options = fox::choose(
        "WebSocket 预设",
        &[
            ("open_ai_responses", "OpenAI Responses"),
            ("generic_json", "通用 JSON"),
        ],
        preset,
        move |name| {
            let value = if name == "generic_json" {
                json!({
                    "type": "generic_json", "handshake_payload": null,
                    "request_template": {
                        "model": "{{model}}", "messages": "{{messages}}", "extra": "{{extra}}"
                    },
                    "delta_text_path": "$.delta", "delta_reasoning_path": null,
                    "done_match_path": "$.done", "done_match_value": true, "error_path": null
                })
            } else {
                json!({"type":"open_ai_responses","store":false})
            };
            d.put(PRESET, value);
        },
    );
    fox::column()
        .gap_2()
        .child(
            fox::row()
                .child(d.field("WebSocket 端点", "/transport/ws/endpoint"))
                .child(fox::form("协议预设", options)),
        )
        .child(
            when(
                move || preset() == "generic_json",
                move || {
                    fox::column()
                        .child(d.json(
                            "握手帧（JSON 或 null）",
                            "/transport/ws/protocol_preset/handshake_payload",
                        ))
                        .child(d.json("请求模板", "/transport/ws/protocol_preset/request_template"))
                        .child(
                            fox::row()
                                .child(d.field(
                                    "译文路径",
                                    "/transport/ws/protocol_preset/delta_text_path",
                                ))
                                .child(d.optional(
                                    "推理路径",
                                    "/transport/ws/protocol_preset/delta_reasoning_path",
                                )),
                        )
                        .child(
                            fox::row()
                                .child(d.field(
                                    "完成标记路径",
                                    "/transport/ws/protocol_preset/done_match_path",
                                ))
                                .child(d.optional(
                                    "错误路径",
                                    "/transport/ws/protocol_preset/error_path",
                                )),
                        )
                        .child(d.json("完成值", "/transport/ws/protocol_preset/done_match_value"))
                },
            )
            .otherwise(move || d.toggle("服务器保存响应", "/transport/ws/protocol_preset/store")),
        )
        .child(d.toggle("框选后预热连接", "/transport/ws/enable_warmup"))
        .child(
            fox::row()
                .child(d.number(
                    "心跳间隔（秒）",
                    "/transport/ws/heartbeat_interval_secs",
                    0,
                    3600,
                ))
                .child(d.number(
                    "空闲断开（秒）",
                    "/transport/ws/idle_disconnect_secs",
                    0,
                    86400,
                )),
        )
        .child(d.json(
            "附加请求头（键值对数组，密钥用 {{api_key}}）",
            "/transport/ws/extra_headers",
        ))
        .child(d.json("子协议（字符串数组）", "/transport/ws/subprotocols"))
}

fn reasoning(d: Draft) -> View {
    let style = move || d.text("/reasoning/wire_style/style");
    let choose_style = fox::choose("推理参数格式", STYLES, style, move |v| {
        let next = match v.as_str() {
            "model_switch" => {
                json!({"style":v,"non_reasoning_model":d.text("/model"),"reasoning_model":""})
            }
            "custom_patch" => json!({"style":v,"disabled_patch":{},"enabled_patch":{}}),
            _ => json!({"style":v}),
        };
        d.put(STYLE, next);
    });
    fox::inset_group()
        .child(
            fox::row()
                .child(d.choose(
                    "默认推理模式",
                    "/reasoning/mode",
                    &[
                        ("inherit", "服务端默认"),
                        ("disabled", "非推理"),
                        ("enabled", "开启推理"),
                    ],
                ))
                .child(fox::form("推理参数格式", choose_style)),
        )
        .child(when(
            move || style() == "model_switch",
            move || {
                fox::row()
                    .child(d.field("非推理模型", "/reasoning/wire_style/non_reasoning_model"))
                    .child(d.field("推理模型", "/reasoning/wire_style/reasoning_model"))
            },
        ))
        .child(when(
            move || style() == "custom_patch",
            move || {
                fox::column()
                    .child(d.json("关闭推理时的 JSON", "/reasoning/wire_style/disabled_patch"))
                    .child(d.json("开启推理时的 JSON", "/reasoning/wire_style/enabled_patch"))
            },
        ))
        .child(
            fox::row()
                .child(fox::form(
                    "推理强度",
                    fox::choose(
                        "推理强度",
                        &[
                            ("", "默认"),
                            ("none", "None"),
                            ("minimal", "Minimal"),
                            ("low", "Low"),
                            ("medium", "Medium"),
                            ("high", "High"),
                        ],
                        move || d.text("/reasoning/effort"),
                        move |v| d.put("/reasoning/effort", (!v.is_empty()).then_some(v)),
                    ),
                ))
                .child(d.number("推理预算（Token）", "/reasoning/budget_tokens", 0, 1000000)),
        )
        .child(d.toggle("单独显示思考过程", "/reasoning/expose_reasoning_stream"))
}

fn test(editor: Editor, d: Draft) {
    if let Err(e) = editor.save() {
        editor.app.notice.set(e);
        return;
    }
    let app = editor.app;
    app.notice.set("已保存".into());
    let token = app.settings.begin();
    let cancel = token.clone();
    let engine = app.engines.with(|e| e.translator.clone());
    let id = d.id();
    let name = d.text("/name");
    editor.test.set("正在连接…".into());
    let task = app
        .runtime()
        .spawn(async move { engine.test_model_connection(&id, cancel).await });
    editor.owner.run(move || {
        spawn(async move {
            let result = task.await;
            if !token.is_cancelled() {
                editor.test.set(match result {
                    Ok(Ok(info)) => format!(
                        "{} · {} · TTFT {} ms",
                        name,
                        info.transport_used,
                        info.ttft.as_millis()
                    ),
                    Ok(Err(e)) => e.to_string(),
                    Err(e) => e.to_string(),
                });
            }
        })
    });
}

pub(super) fn models(editor: Editor) -> View {
    let models = editor.models;
    fox::column()
        .gap_3()
        .child(
            fox::row()
                .child(models.pick("模型配置"))
                .child(fox::btn("新增模型", move || {
                    models.add(new_model(&models.next_id("model")));
                }))
                .child(
                    fox::btn("删除模型", move || {
                        if let Some(d) = models.current.get_untracked() {
                            models.remove(d);
                        }
                    })
                    .disabled(move || models.current.get().is_none()),
                ),
        )
        .child(when(
            move || models.current.get().is_none(),
            || fox::sub("先添加模型，再到翻译 Agent 中绑定模型。"),
        ))
        .child(models.form(move |d| {
            let has_ws = move || !d.get("/transport/ws").is_null();
            fox::column()
                .gap_3()
                .child(
                    fox::row()
                        .child(d.field("配置名称", "/name"))
                        .child(d.choose("服务商", "/provider", PROVIDERS)),
                )
                .child(
                    fox::row()
                        .child(d.field("模型 ID", "/model"))
                        .child(d.key(editor.app, "/secret_ref")),
                )
                .child(
                    fox::row()
                        .child(d.toggle("支持视觉输入", "/supports_vision").flex_1())
                        .child(
                            fox::btn("保存并测试连接", move || test(editor, d))
                                .test_id("test-connection"),
                        ),
                )
                .child(when(
                    move || !editor.test.get().is_empty(),
                    move || fox::sub(move || editor.test.get()).selectable(true),
                ))
                .child(
                    fox::inset_group()
                        .child(
                            fox::row()
                                .child(fox::form(
                                    "传输模式",
                                    fox::choose(
                                        "传输模式",
                                        MODES,
                                        move || d.text("/transport/mode"),
                                        move |v| {
                                            if v != "http_sse_only" && !has_ws() {
                                                d.put("/transport/ws", ws());
                                            }
                                            d.put("/transport/mode", v);
                                        },
                                    ),
                                ))
                                .child(d.choose(
                                    "HTTP 版本",
                                    "/transport/http_compat/version",
                                    HTTP,
                                )),
                        )
                        .child(d.optional("HTTP 端点", "/transport/http_endpoint"))
                        .child(d.toggle(
                            "HTTP/2 失败时回退到 HTTP/1.1",
                            "/transport/http_compat/fallback_to_http1_1",
                        ))
                        .child(d.optional("代理地址", "/transport/http_compat/proxy_url"))
                        .child(
                            fox::row()
                                .child(d.number(
                                    "连接超时（ms）",
                                    "/transport/http_compat/connect_timeout_ms",
                                    1,
                                    600000,
                                ))
                                .child(d.number(
                                    "首字节超时（ms）",
                                    "/transport/http_compat/first_byte_timeout_ms",
                                    1,
                                    600000,
                                )),
                        )
                        .child(when(has_ws, move || websocket(d))),
                )
                .child(reasoning(d))
                .child(fox::sub(move || format!("配置 ID   {}", d.id())))
                .child(d.json("回退模型 ID（字符串数组）", "/fallback_model_ids"))
        }))
}

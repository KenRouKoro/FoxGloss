use super::*;
use foxgloss_core::transport::HttpCompatConfig;
use foxgloss_llm::catalog::{complete_endpoint, default_endpoint, list_models};
use nsh_base::{SelectEvent, SelectItem};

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

const OPENAI_WS: &str = "wss://api.openai.com/v1/responses";

fn ws(d: Draft) -> Value {
    use foxgloss_core::transport::{WebSocketConfig, WsProtocolPreset};
    let default = d.text("/provider") == "open_ai_responses"
        && d.get("/transport/http_endpoint").as_str()
            == default_endpoint(ProviderKind::OpenAiResponses);
    json!(WebSocketConfig {
        endpoint: if default {
            OPENAI_WS.into()
        } else {
            String::new()
        },
        protocol_preset: WsProtocolPreset::OpenAiResponses { store: false },
        extra_headers: Vec::new(),
        subprotocols: Vec::new(),
        heartbeat_interval_secs: 30,
        idle_disconnect_secs: 120,
        enable_warmup: false
    })
}

fn new_model(app: AppStore, id: &str) -> Value {
    use foxgloss_core::{
        reasoning::{ReasoningConfig, ReasoningMode, ReasoningWireStyle},
        transport::{TransportConfig, TransportMode},
    };
    json!(ModelProfile {
        id: id.into(),
        name: app.text("新模型"),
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
            http_endpoint: default_endpoint(ProviderKind::OpenAiResponses).map(str::to_owned),
            ws: None,
            http_compat: HttpCompatConfig::default()
        }
    })
}

fn websocket(d: Draft) -> fox::Flex {
    let preset = move || d.text("/transport/ws/protocol_preset/type");
    let options = fox::pick(
        d.app.text_fn("WebSocket 预设"),
        move || {
            vec![
                (
                    "open_ai_responses".to_owned(),
                    "OpenAI Responses".to_owned(),
                ),
                ("generic_json".to_owned(), d.app.text("通用 JSON")),
            ]
        },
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
    fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Medium)
        .child(
            fox::divider()
                .title(d.app.text_fn("WebSocket 配置"))
                .title_placement(fox::TitlePlacement::Left),
        )
        .child(
            form_grid(fox::Responsive::new(1).s(2))
                .item(fox::grid_item().child(d.field("WebSocket 端点", "/transport/ws/endpoint")))
                .item(fox::grid_item().child(fox::form(d.app.text_fn("协议预设"), options))),
        )
        .child(
            when(
                move || preset() == "generic_json",
                move || {
                    fox::flex()
                        .vertical()
                        .nowrap()
                        .size(fox::SpaceSize::Small)
                        .child(d.json(
                            "握手帧（JSON 或 null）",
                            "/transport/ws/protocol_preset/handshake_payload",
                        ))
                        .child(d.json("请求模板", "/transport/ws/protocol_preset/request_template"))
                        .child(
                            form_grid(2)
                                .item(fox::grid_item().child(d.field(
                                    "译文路径",
                                    "/transport/ws/protocol_preset/delta_text_path",
                                )))
                                .item(fox::grid_item().child(d.optional(
                                    "推理路径",
                                    "/transport/ws/protocol_preset/delta_reasoning_path",
                                ))),
                        )
                        .child(
                            form_grid(2)
                                .item(fox::grid_item().child(d.field(
                                    "完成标记路径",
                                    "/transport/ws/protocol_preset/done_match_path",
                                )))
                                .item(fox::grid_item().child(d.optional(
                                    "错误路径",
                                    "/transport/ws/protocol_preset/error_path",
                                ))),
                        )
                        .child(d.json("完成值", "/transport/ws/protocol_preset/done_match_value"))
                },
            )
            .otherwise(move || d.toggle("服务器保存响应", "/transport/ws/protocol_preset/store")),
        )
        .child(d.toggle("框选后预热连接", "/transport/ws/enable_warmup"))
        .child(
            form_grid(2)
                .item(fox::grid_item().child(d.number(
                    "心跳间隔（秒）",
                    "/transport/ws/heartbeat_interval_secs",
                    0,
                    3600,
                )))
                .item(fox::grid_item().child(d.number(
                    "空闲断开（秒）",
                    "/transport/ws/idle_disconnect_secs",
                    0,
                    86400,
                ))),
        )
        .child(d.json(
            "附加请求头（键值对数组，密钥用 {{api_key}}）",
            "/transport/ws/extra_headers",
        ))
        .child(d.json("子协议（字符串数组）", "/transport/ws/subprotocols"))
}

fn reasoning(d: Draft) -> View {
    let style = move || d.text("/reasoning/wire_style/style");
    let choose_style = fox::pick(
        d.app.text_fn("推理参数格式"),
        move || {
            STYLES
                .iter()
                .map(|(key, label)| (key.to_string(), d.app.text(label)))
                .collect()
        },
        style,
        move |v| {
            let next = match v.as_str() {
                "model_switch" => {
                    json!({"style":v,"non_reasoning_model":d.text("/model"),"reasoning_model":""})
                }
                "custom_patch" => json!({"style":v,"disabled_patch":{},"enabled_patch":{}}),
                _ => json!({"style":v}),
            };
            d.put(STYLE, next);
        },
    );
    fox::inset_group()
        .child(
            fox::divider()
                .title(d.app.text_fn("推理设置"))
                .title_placement(fox::TitlePlacement::Left),
        )
        .child(
            form_grid(2)
                .item(fox::grid_item().child(d.choose(
                    "默认推理模式",
                    "/reasoning/mode",
                    &[
                        ("inherit", "服务端默认"),
                        ("disabled", "非推理"),
                        ("enabled", "开启推理"),
                    ],
                )))
                .item(
                    fox::grid_item().child(fox::form(d.app.text_fn("推理参数格式"), choose_style)),
                ),
        )
        .child(when(
            move || style() == "model_switch",
            move || {
                form_grid(2)
                    .item(
                        fox::grid_item().child(
                            d.field("非推理模型", "/reasoning/wire_style/non_reasoning_model"),
                        ),
                    )
                    .item(
                        fox::grid_item()
                            .child(d.field("推理模型", "/reasoning/wire_style/reasoning_model")),
                    )
            },
        ))
        .child(when(
            move || style() == "custom_patch",
            move || {
                fox::flex()
                    .vertical()
                    .nowrap()
                    .size(fox::SpaceSize::Small)
                    .child(d.json("关闭推理时的 JSON", "/reasoning/wire_style/disabled_patch"))
                    .child(d.json("开启推理时的 JSON", "/reasoning/wire_style/enabled_patch"))
            },
        ))
        .child(
            form_grid(2)
                .item(fox::grid_item().child(fox::form(
                    d.app.text_fn("推理强度"),
                    fox::pick(
                        d.app.text_fn("推理强度"),
                        move || {
                            vec![
                                ("".to_owned(), d.app.text("默认")),
                                ("none".to_owned(), "None".to_owned()),
                                ("minimal".to_owned(), "Minimal".to_owned()),
                                ("low".to_owned(), "Low".to_owned()),
                                ("medium".to_owned(), "Medium".to_owned()),
                                ("high".to_owned(), "High".to_owned()),
                            ]
                        },
                        move || d.text("/reasoning/effort"),
                        move |v| d.put("/reasoning/effort", (!v.is_empty()).then_some(v)),
                    ),
                )))
                .item(fox::grid_item().child(d.number(
                    "推理预算（Token）",
                    "/reasoning/budget_tokens",
                    0,
                    1000000,
                ))),
        )
        .child(d.toggle("单独显示思考过程", "/reasoning/expose_reasoning_stream"))
}

fn default_style(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::DeepSeek => "thinking_type_object",
        ProviderKind::Qwen => "enable_thinking_bool",
        ProviderKind::Gemini => "gemini_thinking_budget",
        ProviderKind::OpenAiResponses => "open_ai_responses_effort",
        _ => "open_ai_chat_effort",
    }
}

fn provider_field(d: Draft) -> View {
    fox::form(
        d.app.text_fn("服务商"),
        fox::pick(
            d.app.text_fn("服务商"),
            move || {
                PROVIDERS
                    .iter()
                    .map(|(key, label)| (key.to_string(), d.app.text(label)))
                    .collect()
            },
            move || d.text("/provider"),
            move |value| {
                let old = serde_json::from_value(d.get("/provider")).unwrap();
                let next = serde_json::from_value(json!(value)).unwrap();
                let address = d.text("/transport/http_endpoint");
                if address.trim().is_empty()
                    || default_endpoint(old) == Some(complete_endpoint(old, &address))
                {
                    d.put("/transport/http_endpoint", default_endpoint(next));
                    if !d.get("/transport/ws").is_null() {
                        let ws_address = d.text("/transport/ws/endpoint");
                        if ws_address.is_empty() || ws_address == OPENAI_WS {
                            d.put(
                                "/transport/ws/endpoint",
                                if next == ProviderKind::OpenAiResponses {
                                    OPENAI_WS
                                } else {
                                    ""
                                },
                            );
                        }
                    }
                }
                if d.text("/reasoning/wire_style/style") == default_style(old) {
                    d.put(STYLE, json!({"style":default_style(next)}));
                }
                d.put("/provider", value);
            },
        ),
    )
}

fn fetch(editor: Editor, d: Draft, open: Signal<bool>) {
    let app = editor.app;
    app.notice.set(String::new());
    let endpoint = d.text("/transport/http_endpoint");
    if endpoint.trim().is_empty() {
        editor
            .status
            .set(Status::Error(app.text("请先填写 HTTP 端点")));
        return;
    }
    let provider = serde_json::from_value(d.get("/provider")).unwrap();
    let compat = serde_json::from_value(d.get("/transport/http_compat")).unwrap();
    let key = d.secret.get_untracked();
    let token = app.settings.begin();
    let cancel = token.clone();
    editor.status.set(Status::Fetching);
    let task = app.runtime().spawn(async move {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(foxgloss_llm::LlmError::Cancelled),
            result = list_models(provider, &endpoint, &compat, key.as_deref()) => result,
        }
    });
    editor.owner.run(move || {
        spawn(async move {
            let result = task.await;
            if token.is_cancelled() || editor.status.get_untracked() != Status::Fetching {
                return;
            }
            editor.status.set(match result {
                Ok(Ok(ids)) => {
                    let count = ids.len();
                    d.upstream.set(ids);
                    request_animation_frame(move |_| {
                        if editor.status.with(|s| matches!(s, Status::Success(_))) {
                            open.try_set(true);
                        }
                    });
                    Status::Success(app.message("已拉取 {} 个模型", &[&count]))
                }
                Ok(Err(foxgloss_llm::LlmError::Network(_))) => {
                    Status::Error(app.text("无法连接服务商，请检查 HTTP 端点和代理设置"))
                }
                Ok(Err(foxgloss_llm::LlmError::HttpStatus(401 | 403))) => {
                    Status::Error(app.text("拉取失败，请检查 API Key 和访问权限"))
                }
                Ok(Err(foxgloss_llm::LlmError::HttpStatus(404))) => {
                    Status::Error(app.text("未找到模型列表接口，请检查 HTTP 端点或手填模型 ID"))
                }
                Ok(Err(e)) => Status::Error(
                    app.message("{}，{}", &[&app.text("拉取失败"), &app.describe(&e)]),
                ),
                Err(_) => Status::Error(app.text("拉取模型失败，请重试")),
            });
        })
    });
}

fn test(editor: Editor, d: Draft) {
    let app = editor.app;
    app.notice.set(String::new());
    if let Err(e) = editor.save(Some(d)) {
        editor.status.set(Status::Error(e));
        return;
    }
    let token = app.settings.begin();
    let cancel = token.clone();
    let engine = app.engines.with(|e| e.translator.clone());
    let id = d.id();
    let name = d.text("/name");
    editor.status.set(Status::Testing);
    let task = app
        .runtime()
        .spawn(async move { engine.test_model_connection(&id, cancel).await });
    editor.owner.run(move || {
        spawn(async move {
            let result = task.await;
            if !token.is_cancelled() && editor.status.get_untracked() == Status::Testing {
                editor.status.set(match result {
                    Ok(Ok(info)) => Status::Success(format!(
                        "{} · {} · {} · TTFT {} ms",
                        app.text("已保存，连接成功"),
                        name,
                        info.transport_used,
                        info.ttft.as_millis()
                    )),
                    Ok(Err(e)) => Status::Error(app.message(
                        "{}，{}",
                        &[&app.text("已保存，连接失败"), &app.describe(&e)],
                    )),
                    Err(_) => Status::Error(app.text("已保存，连接测试中断，请重试")),
                });
            }
        })
    });
}

fn upstream_picker(d: Draft, open: Signal<bool>) -> impl IntoElement {
    when(
        move || d.upstream.with(|ids| !ids.is_empty()),
        move || {
            fox::gated_pick(
                d.app.text_fn("上游模型"),
                move || {
                    d.upstream.with(|ids| {
                        ids.iter()
                            .map(|id| SelectItem::new(id.clone(), id.clone()))
                            .collect()
                    })
                },
                move || {
                    let id = d.text("/model");
                    if d.upstream.with(|ids| ids.contains(&id)) {
                        id
                    } else {
                        d.app.text("选择上游模型")
                    }
                },
                move |id| d.put("/model", id),
            )
            .searchable(true)
            .search_test_id("upstream-search")
            .search_accessibility_label(move || Some(SharedString::from(d.app.text("搜索模型 ID"))))
            .search_placeholder(move || Some(SharedString::from(d.app.text("搜索模型 ID"))))
            .search_class("px-2 h-[30px] bg-field text-ink text-[13px] placeholder:text-body")
            .empty(fox::label(d.app.text_fn("没有匹配的模型")).p_2())
            .open(move || Some(open.get()))
            .on_open_change(move |event: &SelectEvent| {
                if let SelectEvent::OpenChange(next, _) = event {
                    open.set(*next);
                }
            })
        },
    )
}

pub(super) fn models(editor: Editor) -> fox::Flex {
    let models = editor.models;
    fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Large)
        .child(
            fox::space()
                .size(fox::SpaceSize::Small)
                .nowrap()
                .child(models.pick("模型配置"))
                .child(fox::btn(editor.app.text_fn("新增模型"), move || {
                    if let Some(blank) = models.rows.get_untracked().into_iter().find(|row| {
                        row.text("/model").is_empty()
                            && row
                                .secret
                                .with_untracked(|key| key.as_deref().unwrap_or_default().is_empty())
                            && row.data.get_untracked() == new_model(editor.app, &row.id())
                            && !row.has_json_edits()
                    }) {
                        editor.status.set(Status::Idle);
                        models.current.set(Some(blank));
                        return;
                    }
                    models.add(new_model(editor.app, &models.next_id("model")));
                }))
                .child(
                    fox::btn(editor.app.text_fn("删除模型"), move || {
                        if let Some(d) = models.current.get_untracked() {
                            models.remove(d);
                        }
                    })
                    .disabled(move || models.current.get().is_none()),
                ),
        )
        .child(when(
            move || models.current.get().is_none(),
            move || {
                fox::sub(
                    editor
                        .app
                        .text_fn("先添加模型，再到翻译 Agent 中绑定模型。"),
                )
            },
        ))
        .child(models.form(move |d| {
            let open = signal(false);
            let has_ws = move || !d.get("/transport/ws").is_null();
            let busy = move || editor.status.with(Status::busy);
            fox::column()
                .gap_3()
                .child(
                    form_grid(2)
                        .item(fox::grid_item().child(d.field("配置名称", "/name")))
                        .item(fox::grid_item().child(provider_field(d)))
                        .item(fox::grid_item().child(d.field("模型 ID", "/model")))
                        .item(fox::grid_item().child(d.key(editor.app, "/secret_ref"))),
                )
                .child(
                    fox::space()
                        .size(fox::SpaceSize::Small)
                        .justify(fox::Justify::SpaceBetween)
                        .child(d.toggle("支持视觉输入", "/supports_vision").flex_shrink_0())
                        .child(
                            fox::space()
                                .size(fox::SpaceSize::Small)
                                .nowrap()
                                .flex_shrink_0()
                                .child(
                                    fox::btn(
                                        move || {
                                            if editor.status.get() == Status::Fetching {
                                                editor.app.text("拉取中…")
                                            } else {
                                                editor.app.text("拉取模型")
                                            }
                                        },
                                        move || fetch(editor, d, open),
                                    )
                                    .test_id("fetch-models")
                                    .disabled(busy),
                                )
                                .child(
                                    fox::btn(
                                        editor.app.text_fn("保存并测试连接"),
                                        move || test(editor, d),
                                    )
                                    .disabled(busy)
                                    .test_id("test-connection"),
                                ),
                        ),
                )
                .child(upstream_picker(d, open))
                .child(
                    fox::inset_group()
                        .child(
                            form_grid(2)
                                .item(fox::grid_item().child(fox::form(
                                    d.app.text_fn("传输模式"),
                                    fox::pick(
                                        d.app.text_fn("传输模式"),
                                        move || {
                                            MODES
                                                .iter()
                                                .map(|(key, label)| {
                                                    (key.to_string(), d.app.text(label))
                                                })
                                                .collect()
                                        },
                                        move || d.text("/transport/mode"),
                                        move |v| {
                                            if v != "http_sse_only" && !has_ws() {
                                                d.put("/transport/ws", ws(d));
                                            }
                                            d.put("/transport/mode", v);
                                        },
                                    ),
                                )))
                                .item(fox::grid_item().child(d.choose(
                                    "HTTP 版本",
                                    "/transport/http_compat/version",
                                    HTTP,
                                ))),
                        )
                        .child(d.field("HTTP 端点", "/transport/http_endpoint"))
                        .child(d.toggle(
                            "HTTP/2 失败时回退到 HTTP/1.1",
                            "/transport/http_compat/fallback_to_http1_1",
                        ))
                        .child(d.optional("代理地址", "/transport/http_compat/proxy_url"))
                        .child(
                            form_grid(2)
                                .item(fox::grid_item().child(d.number(
                                    "连接超时（ms）",
                                    "/transport/http_compat/connect_timeout_ms",
                                    1,
                                    600000,
                                )))
                                .item(fox::grid_item().child(d.number(
                                    "首字节超时（ms）",
                                    "/transport/http_compat/first_byte_timeout_ms",
                                    1,
                                    600000,
                                ))),
                        )
                        .child(when(
                            move || has_ws() && d.text("/transport/mode") != "http_sse_only",
                            move || websocket(d),
                        )),
                )
                .child(reasoning(d))
                .child(
                    fox::divider()
                        .title(d.app.text_fn("高级与回退"))
                        .title_placement(fox::TitlePlacement::Left),
                )
                .child(fox::sub(move || d.app.message("配置 ID   {}", &[&d.id()])))
                .child(d.json("回退模型 ID（字符串数组）", "/fallback_model_ids"))
        }))
}

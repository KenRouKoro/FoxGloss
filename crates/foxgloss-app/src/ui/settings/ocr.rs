use super::*;
use foxgloss_core::transport::HttpCompatConfig;
use foxgloss_ocr::{PaddleOcrOnnx, WindowsOneOcrProbe, try_available_recognizer_languages};
use std::path::Path;

fn chain(editor: Editor) -> View {
    let sources = editor.ocr;
    let default = editor.default_ocr;
    let ids = editor.chain;
    let options = move || {
        sources
            .rows
            .get()
            .iter()
            .filter(|d| d.get("/enabled") == true)
            .map(|d| (d.id(), d.text("/name")))
            .collect()
    };
    fox::inset_group()
        .gap_2()
        .child(
            fox::row()
                .child(fox::label("默认源").w(px(80.)))
                .child(view().flex_1().child(fox::pick(
                    "默认 OCR 源",
                    options,
                    move || default.get(),
                    move |id| {
                        let old = default.get_untracked();
                        ids.update(|list| {
                            if let Some(index) = list.iter().position(|v| *v == id) {
                                list[index] = old;
                            }
                        });
                        default.set(id);
                    },
                ))),
        )
        .child(fox::sub("识别失败后依次尝试以下来源"))
        .child(each(
            move || ids.get(),
            String::clone,
            move |id, index| {
                let key = id.get_untracked();
                fox::row()
                    .child(
                        fox::label(move || {
                            sources
                                .options()
                                .into_iter()
                                .find(|(k, _)| *k == id.get())
                                .map(|(_, name)| name)
                                .unwrap_or_else(|| id.get())
                        })
                        .flex_1(),
                    )
                    .child(
                        tool(Icon::ArrowUp, "上移", move || {
                            let i = index.get_untracked();
                            ids.update(|v| v.swap(i, i - 1));
                        })
                        .test_id(&format!("up-{key}"))
                        .disabled(move || index.get() == 0),
                    )
                    .child(
                        tool(Icon::ArrowDown, "下移", move || {
                            let i = index.get_untracked();
                            ids.update(|v| v.swap(i, i + 1));
                        })
                        .test_id(&format!("down-{key}"))
                        .disabled(move || index.get() + 1 >= ids.with(Vec::len)),
                    )
                    .child(tool(Icon::Remove, "移出回退链", move || {
                        ids.update(|v| v.retain(|k| *k != id.get_untracked()))
                    }))
            },
        ))
}

fn local_status(app: AppStore) -> View {
    let languages = signal("正在读取语言列表…".to_string());
    let probe = signal("正在探测 OneOCR…".to_string());
    let task = app.runtime().spawn_blocking(|| {
        let languages = match try_available_recognizer_languages() {
            Ok(langs) if langs.is_empty() => "未安装识别语言，请在 Windows 设置中添加语言包".into(),
            Ok(langs) => langs
                .into_iter()
                .map(|l| format!("{} ({})", l.display_name, l.language_tag))
                .collect::<Vec<_>>()
                .join("、"),
            Err(e) => e.to_string(),
        };
        let probe = match WindowsOneOcrProbe::new("oneocr").probe() {
            Ok(dir) => format!("已找到 {}，当前仅支持探测", dir.display()),
            Err(e) => e.to_string(),
        };
        (languages, probe)
    });
    spawn(async move {
        match task.await {
            Ok((list, status)) => {
                languages.set(list);
                probe.set(status);
            }
            Err(e) => {
                languages.set(e.to_string());
                probe.set(e.to_string());
            }
        }
    });
    fox::column()
        .child(fox::label("Windows Media OCR 语言"))
        .child(fox::sub(move || languages.get()))
        .child(fox::label("Windows OneOCR"))
        .child(fox::sub(move || probe.get()))
}

fn provider(editor: Editor, d: Draft) -> View {
    match d.text("/provider/kind").as_str() {
        "windows_media_ocr" => fox::column()
            .child(d.optional("语言代码（留空使用系统语言）", "/provider/language_tag")),
        "paddle_ocr_onnx" => fox::column()
            .child(d.field("PaddleOCR 模型目录", "/provider/model_dir"))
            .child(fox::sub(move || {
                match PaddleOcrOnnx::check_model_dir(Path::new(&d.text("/provider/model_dir"))) {
                    Ok(status) if status.models_ready() => "模型文件已就绪".into(),
                    Ok(status) => format!("缺少文件  {}", status.missing_files.join("、")),
                    Err(e) => e.to_string(),
                }
            }))
            .child(d.toggle("使用 DirectML 加速", "/provider/use_directml"))
            .child(fox::sub(
                "需要 ONNX Runtime 1.18 或更高版本。可用 ORT_DYLIB_PATH 指定运行库。",
            )),
        "vision_llm" => fox::column()
            .child(editor.model_pick(d, "/provider/model_profile_id", true))
            .child(d.optional("识别提示词", "/provider/prompt_override"))
            .child(d.toggle("请求文字坐标", "/provider/request_bbox_json")),
        "generic_http" => fox::column()
            .gap_2()
            .child(
                fox::row()
                    .child(d.field("HTTP 端点", "/provider/endpoint"))
                    .child(d.field("方法", "/provider/method")),
            )
            .child(d.key(editor.app, "/provider/secret_ref"))
            .child(d.json(
                "请求头（键值对数组，密钥用 {{api_key}}）",
                "/provider/headers",
            ))
            .child(d.choose(
                "请求格式",
                "/provider/payload_mode",
                &[
                    ("base64_json", "Base64 JSON"),
                    ("multipart_form", "Multipart 表单"),
                ],
            ))
            .child(d.optional(
                "请求模板（图像用 {{image_base64}}）",
                "/provider/body_template",
            ))
            .child(
                fox::row()
                    .child(d.field("文字 JSONPath", "/provider/text_json_path"))
                    .child(d.optional("坐标 JSONPath", "/provider/bbox_json_path")),
            )
            .child(d.choose("HTTP 版本", "/provider/http_compat/version", models::HTTP))
            .child(d.optional("代理地址", "/provider/http_compat/proxy_url"))
            .child(
                fox::row()
                    .child(d.number(
                        "连接超时（ms）",
                        "/provider/http_compat/connect_timeout_ms",
                        1,
                        600000,
                    ))
                    .child(d.number(
                        "首字节超时（ms）",
                        "/provider/http_compat/first_byte_timeout_ms",
                        1,
                        600000,
                    )),
            )
            .child(d.toggle(
                "HTTP/2 失败时回退到 HTTP/1.1",
                "/provider/http_compat/fallback_to_http1_1",
            )),
        _ => fox::column().child(fox::sub("OneOCR 仅提供本机探测")),
    }
}

fn source_form(editor: Editor, d: Draft) -> View {
    let current = move || d.id() == editor.default_ocr.get();
    let remove_from_chain = move || editor.chain.update(|v| v.retain(|id| *id != d.id()));
    let enabled = fox::toggle(
        "启用",
        move || d.get("/enabled") == true,
        move || {
            let enabled = d.get("/enabled") != true;
            d.put("/enabled", enabled);
            if !enabled {
                remove_from_chain();
            }
        },
    )
    .w(px(100.))
    .disabled(current);
    let append = fox::btn("加入回退链", move || {
        editor.chain.update(|v| v.push(d.id()))
    })
    .disabled(move || {
        current() || d.get("/enabled") != true || editor.chain.with(|v| v.contains(&d.id()))
    });
    let remove = when(
        move || {
            matches!(
                d.text("/provider/kind").as_str(),
                "generic_http" | "vision_llm"
            )
        },
        move || {
            tool(Icon::Trash, "删除来源", move || {
                remove_from_chain();
                editor.ocr.remove(d);
            })
            .disabled(current)
        },
    );
    fox::column()
        .gap_2()
        .child(
            fox::row()
                .child(d.field("来源名称", "/name"))
                .child(enabled)
                .child(append)
                .child(remove),
        )
        .child(provider(editor, d))
}

pub(super) fn ocr(editor: Editor) -> View {
    use foxgloss_core::ocr::{HttpOcrPayloadMode, OcrProfile, OcrProviderConfig};
    let sources = editor.ocr;
    let add_vision = fox::btn("新增视觉模型源", move || {
        let model = editor
            .models
            .rows
            .get_untracked()
            .into_iter()
            .find(|m| m.get("/supports_vision") == true)
            .map(|m| m.id())
            .unwrap_or_default();
        let provider = OcrProviderConfig::VisionLlm {
            model_profile_id: model,
            prompt_override: None,
            request_bbox_json: false,
        };
        sources.add(json!(OcrProfile {
            id: sources.next_id("vision"),
            name: "Vision LLM".into(),
            enabled: false,
            provider
        }));
    });
    let add_http = fox::btn("新增 HTTP 源", move || {
        let provider = OcrProviderConfig::GenericHttp {
            endpoint: String::new(),
            method: "POST".into(),
            headers: Vec::new(),
            secret_ref: None,
            payload_mode: HttpOcrPayloadMode::Base64Json,
            body_template: None,
            text_json_path: "$.text".into(),
            bbox_json_path: None,
            http_compat: HttpCompatConfig::default(),
        };
        sources.add(json!(OcrProfile {
            id: sources.next_id("http"),
            name: "HTTP OCR".into(),
            enabled: false,
            provider
        }));
    });
    fox::column()
        .gap_3()
        .child(chain(editor))
        .child(
            fox::row()
                .child(sources.pick("OCR 配置"))
                .child(add_vision)
                .child(add_http),
        )
        .child(sources.form(move |d| source_form(editor, d)))
        .child(fox::line())
        .child(local_status(editor.app))
}

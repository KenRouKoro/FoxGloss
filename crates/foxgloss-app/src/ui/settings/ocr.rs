use super::*;
use crate::i18n::Localize;
use foxgloss_core::ocr::{PaddleHardware, PaddlePerformance, PaddlePreset};
use foxgloss_core::transport::HttpCompatConfig;
use foxgloss_llm::CancellationToken;
use foxgloss_ocr::{
    PADDLE_BUNDLED, PaddleInstallError, PaddleInstallProgress, PaddleOcrOnnx, WindowsOneOcrProbe,
    detect_paddle_hardware, install_paddle, paddle_runtime_present,
    try_available_recognizer_languages,
};
use nsh_core::element::{SignalEquals, signal_with};
use std::path::{Path, PathBuf};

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
            fox::divider()
                .title(editor.app.text_fn("默认源与回退链"))
                .title_placement(fox::TitlePlacement::Left),
        )
        .child(
            fox::space()
                .size(fox::SpaceSize::Small)
                .nowrap()
                .child(fox::label(editor.app.text_fn("默认源")).flex_shrink_0())
                .child(view().flex_1().min_w(px(0.)).child(fox::pick(
                    editor.app.text_fn("默认 OCR 源"),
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
        .child(note(editor.app.text_fn("识别失败后依次尝试以下来源")))
        .child(each(
            move || ids.get(),
            String::clone,
            move |id, index| {
                let key = id.get_untracked();
                fox::space()
                    .size(fox::SpaceSize::Small)
                    .nowrap()
                    .child(
                        fox::label(move || {
                            sources
                                .options()
                                .into_iter()
                                .find(|(k, _)| *k == id.get())
                                .map(|(_, name)| name)
                                .unwrap_or_else(|| id.get())
                        })
                        .select_text()
                        .flex_1(),
                    )
                    .child(
                        tool(Icon::ArrowUp, editor.app.text_fn("上移"), move || {
                            let i = index.get_untracked();
                            ids.update(|v| v.swap(i, i - 1));
                        })
                        .test_id(&format!("up-{key}"))
                        .disabled(move || index.get() == 0),
                    )
                    .child(
                        tool(Icon::ArrowDown, editor.app.text_fn("下移"), move || {
                            let i = index.get_untracked();
                            ids.update(|v| v.swap(i, i + 1));
                        })
                        .test_id(&format!("down-{key}"))
                        .disabled(move || index.get() + 1 >= ids.with(Vec::len)),
                    )
                    .child(tool(
                        Icon::Remove,
                        editor.app.text_fn("移出回退链"),
                        move || ids.update(|v| v.retain(|k| *k != id.get_untracked())),
                    ))
            },
        ))
}

fn local_status(app: AppStore) -> View {
    let languages = signal(app.text("正在读取语言列表…"));
    let probe = signal(app.text("正在探测 OneOCR…"));
    // The worker has no NSH owner. Read signals and format results on the UI thread.
    let language = app.language();
    let task = app.runtime().spawn_blocking(|| {
        (
            try_available_recognizer_languages(),
            WindowsOneOcrProbe::new("oneocr").probe(),
        )
    });
    spawn(async move {
        match task.await {
            Ok((list, status)) => {
                languages.set(match list {
                    Ok(langs) if langs.is_empty() => {
                        app.text("未安装识别语言，请在 Windows 设置中添加语言包")
                    }
                    Ok(langs) => langs
                        .into_iter()
                        .map(|l| {
                            crate::i18n::ocr_language(language, &l.language_tag, &l.display_name)
                        })
                        .collect::<Vec<_>>()
                        .join(&app.text("、")),
                    Err(e) => app.describe(&e),
                });
                probe.set(match status {
                    Ok(dir) => app.message("已找到 {}，当前仅支持探测", &[&dir.display()]),
                    Err(e) => app.describe(&e),
                });
            }
            Err(e) => {
                languages.set(e.to_string());
                probe.set(e.to_string());
            }
        }
    });
    fox::inset_group().child(
        form_grid(2)
            .items_start()
            .item(
                fox::grid_item().child(
                    fox::flex()
                        .vertical()
                        .nowrap()
                        .size(fox::SpaceSize::Small)
                        .child(
                            fox::label(app.text_fn("Windows Media OCR 语言"))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(note(move || languages.get())),
                ),
            )
            .item(
                fox::grid_item().child(
                    fox::flex()
                        .vertical()
                        .nowrap()
                        .size(fox::SpaceSize::Small)
                        .child(fox::label("Windows OneOCR").font_weight(FontWeight::SEMIBOLD))
                        .child(note(move || probe.get())),
                ),
            ),
    )
}

enum InstallStatus {
    Idle,
    Preparing,
    Progress(PaddleInstallProgress),
    Finished(Result<(), PaddleInstallError>),
    Interrupted(tokio::task::JoinError),
}

/// Installation belongs to the settings window. Changing tabs or providers replaces
/// the form, so the task must never capture signals owned by that form.
#[derive(Clone, Copy)]
pub(super) struct Installer {
    dir: Signal<PathBuf>,
    status: Signal<InstallStatus>,
    running: Memo<bool>,
    cancel: Stored<CancellationToken>,
}

impl Installer {
    pub(super) fn new() -> Self {
        let cancel = stored(CancellationToken::new());
        cleanup(move || {
            cancel.try_with(|token| token.cancel());
        });
        let status = signal_with(InstallStatus::Idle, SignalEquals::Never);
        let running = computed(move || {
            status.with(|s| matches!(s, InstallStatus::Preparing | InstallStatus::Progress(_)))
        });
        Self {
            dir: signal(PathBuf::new()),
            status,
            running,
            cancel,
        }
    }

    fn message(self, app: AppStore, dir: &Path) -> String {
        if self.dir.with(|current| current != dir) {
            return String::new();
        }
        self.status.with(|s| match s {
            InstallStatus::Idle => String::new(),
            InstallStatus::Preparing => app.text("准备安装 PP-OCRv5…"),
            InstallStatus::Progress(progress) => progress.localized(app.language()),
            InstallStatus::Finished(Ok(())) => app.text("PP-OCRv5 已安装"),
            InstallStatus::Finished(Err(e)) => e.localized(app.language()),
            InstallStatus::Interrupted(e) => app.message("安装失败，{}", &[e]),
        })
    }

    fn start(self, editor: Editor, d: Draft) {
        if self.running.get_untracked() {
            return;
        }
        let dir = model_dir(d);
        self.dir.set(dir.clone());
        let cancel = self.cancel.get();
        self.status.set(InstallStatus::Preparing);
        let (progress_tx, mut progress_rx) = tokio::sync::mpsc::channel(16);
        let mut task = editor.app.runtime().spawn(async move {
            install_paddle(&dir, cancel, move |message| {
                let _ = progress_tx.try_send(message);
            })
            .await
        });
        editor.owner.run(move || {
            spawn(async move {
                let result = loop {
                    tokio::select! {
                        biased;
                        Some(message) = progress_rx.recv() => self.status.set(InstallStatus::Progress(message)),
                        result = &mut task => break result,
                    }
                };
                self.status.set(match result {
                    Ok(Ok(())) => {
                        // Models may have been missing at startup. Retry saved sources only.
                        editor.app.preload_ocr();
                        InstallStatus::Finished(Ok(()))
                    }
                    Ok(result) => InstallStatus::Finished(result),
                    Err(e) => InstallStatus::Interrupted(e),
                });
            })
        });
    }
}

fn model_dir(d: Draft) -> PathBuf {
    PaddleOcrOnnx::resolve_model_dir(Path::new(&d.text("/provider/model_dir")))
}

fn preload_status(d: Draft) -> String {
    use crate::preload::State;
    let id = d.id();
    let saved = d.app.config.with(|config| {
        config.ocr.profiles.iter().any(|p| {
            p.id == id
                && p.enabled
                && d.get("/enabled") == true
                && d.get("/provider") == json!(p.provider)
        })
    });
    d.app
        .preload
        .states
        .with(|states| match states.get(&id).filter(|_| saved) {
            Some(State::Loading) => d.app.text("正在预加载模型…"),
            Some(State::Ready) => d.app.text("模型已预加载"),
            Some(State::Loaded) => d.app.text("模型已加载"),
            Some(State::Released) => d.app.text("空闲模型已释放，下次识别时重新加载。"),
            Some(State::Failed(error)) => {
                d.app.message("预加载失败，{}", &[&d.app.describe(error)])
            }
            None => d.app.text("占用内存或显存，缩短首次识别的等待时间。"),
        })
}

// Keep numeric overrides from config.json visible alongside the sorted presets.
fn paddle_choices(d: Draft, path: &str, presets: &[u64]) -> Vec<u64> {
    let mut values = presets.to_vec();
    if let Some(n) = d.get(path).as_u64()
        && let Err(index) = values.binary_search(&n)
    {
        values.insert(index, n);
    }
    values
}

fn paddle_limit(
    d: Draft,
    title: &'static str,
    path: &'static str,
    choices: &'static [u64],
    automatic: impl Fn() -> usize + Copy + 'static,
) -> View {
    fox::form(
        d.app.text_fn(title),
        fox::pick(
            d.app.text_fn(title),
            move || {
                let label = d.app.message("自动（{}）", &[&automatic()]);
                let mut options = vec![("null".into(), label)];
                let values = paddle_choices(d, path, choices);
                options.extend(values.into_iter().map(|n| (n.to_string(), n.to_string())));
                options
            },
            move || d.get(path).to_string(),
            move |v| d.put(path, v.parse::<u32>().ok()),
        ),
    )
}

fn idle_timeout(d: Draft) -> View {
    const PATH: &str = "/provider/idle_timeout_secs";
    let title = d.app.text_fn("空闲后释放模型");
    fox::form(
        title,
        fox::pick(
            title,
            move || {
                let mut times = paddle_choices(d, PATH, &[0, 15, 30, 60, 120, 300, 600, 1800]);
                times.rotate_left(1); // Put “Never” last.
                times
                    .into_iter()
                    .map(|t| {
                        let label = match t {
                            0 => d.app.text("从不释放"),
                            t if t % 60 == 0 => d.app.message("{} 分钟", &[&(t / 60)]),
                            _ => d.app.message("{} 秒", &[&t]),
                        };
                        (t.to_string(), label)
                    })
                    .collect()
            },
            move || d.get(PATH).to_string(),
            move |v| {
                if let Ok(t) = v.parse::<u32>() {
                    d.put(PATH, t);
                }
            },
        ),
    )
}

fn apply_performance(d: Draft, performance: PaddlePerformance) {
    let mut provider = d.get("/provider");
    for (key, value) in json!(performance).as_object().unwrap() {
        provider[key] = value.clone();
    }
    d.put("/provider", provider);
}

fn format_mib(mib: u64) -> (u64, bool) {
    if mib >= 1024 {
        ((mib + 512) / 1024, true)
    } else {
        (mib, false)
    }
}

fn hardware_summary(app: AppStore, hardware: PaddleHardware, directml: bool) -> String {
    let mut parts = Vec::new();
    if directml {
        if let Some(vram) = hardware.dedicated_vram_mib {
            let (amount, is_gib) = format_mib(vram);
            parts.push(if is_gib {
                app.message("{} GiB 显存", &[&amount])
            } else {
                app.message("{} MiB 显存", &[&amount])
            });
        }
    } else {
        parts.push(app.message("{} 核", &[&hardware.cpu_cores]));
    }
    if let Some(ram) = hardware.total_ram_mib {
        let (amount, is_gib) = format_mib(ram);
        if is_gib {
            parts.push(app.message("{} GiB 内存", &[&amount]));
        }
    }
    if parts.is_empty() {
        parts.push(app.message("{} 核", &[&hardware.cpu_cores]));
    }
    parts.join(" · ")
}

fn paddle_performance(d: Draft) -> View {
    const PRESETS: [(PaddlePreset, &str, &str); 3] = [
        (
            PaddlePreset::HighPerformance,
            "高性能",
            "paddle-preset-high",
        ),
        (PaddlePreset::Balanced, "平衡", "paddle-preset-balanced"),
        (PaddlePreset::LowMemory, "低显存", "paddle-preset-low"),
    ];
    let defaults = PaddlePerformance::default();
    let hardware = detect_paddle_hardware();
    let directml = move || d.get("/provider/use_directml") == true;
    let current_preset = move || {
        serde_json::from_value::<PaddlePerformance>(d.get("/provider"))
            .ok()
            .and_then(|p| p.preset_on(hardware, directml()))
    };
    let active_index = move || match current_preset() {
        Some(PaddlePreset::HighPerformance) => Some(0_usize),
        Some(PaddlePreset::Balanced) => Some(1),
        Some(PaddlePreset::LowMemory) => Some(2),
        None => None,
    };
    let advanced_open = signal(false);

    // Keep one sliding highlight behind the three preset buttons, and hide it for custom values.
    let mut preset_bar = fox::surface_motion(fox::row())
        .gap_0()
        .bg(|| role("segment"))
        .child(
            fox::surface_motion(view())
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(1. / 3.))
                .translate_x(move || relative(active_index().unwrap_or(1) as f32))
                .opacity(move || if active_index().is_some() { 1_f32 } else { 0. })
                .pointer_events(PointerEvents::None)
                .bg(|| theme().primary),
        );
    for (preset, title, test_id) in PRESETS {
        let selected = move || current_preset() == Some(preset);
        preset_bar = preset_bar.child(
            fox::segment_tab(d.app.text_fn(title), selected, move || {
                apply_performance(
                    d,
                    PaddlePerformance::for_preset_on(preset, hardware, directml()),
                );
            })
            .test_id(test_id),
        );
    }

    let summary = move || match current_preset() {
        Some(PaddlePreset::HighPerformance) => {
            let dml = directml();
            let perf = PaddlePerformance::high_performance_for(hardware, dml);
            let batch = perf.batch_size_for(dml);
            let threads = match perf.threads {
                Some(n) => n.to_string(),
                None => d.app.message("自动（{}）", &[&perf.threads_for(dml)]),
            };
            let spec = hardware_summary(d.app, hardware, dml);
            d.app.message(
                "按当前设备配置（{}）：每批 {} · 线程 {} · 常驻内存",
                &[&spec, &batch, &threads],
            )
        }
        Some(PaddlePreset::Balanced) => d
            .app
            .text("兼顾识别速度与资源占用，空闲 2 分钟后释放模型。"),
        Some(PaddlePreset::LowMemory) => d
            .app
            .text("减小批量并更快释放模型，适合内存或显存紧张的设备。"),
        None => d.app.text("当前为自定义设置，展开高级设置可调整。"),
    };

    let custom_badge = when(
        move || current_preset().is_none(),
        move || {
            fox::sub(d.app.text_fn("自定义"))
                .test_id("paddle-custom-badge")
                .flex_shrink_0()
        },
    );

    let advanced_toggle = fox::action(move || advanced_open.update(|open| *open = !*open))
        .test_id("paddle-advanced-toggle")
        .accessibility_label(move || Some(SharedString::from(d.app.text("高级设置"))))
        .selected(move || advanced_open.get())
        .w_full()
        .px_2()
        .justify_between()
        .text_color(|| role("body"))
        .hover(|s| {
            s.bg(|| {
                role(if fox::borderless() {
                    "plain-hover"
                } else {
                    "subtle"
                })
            })
            .text_color(|| role("ink"))
        })
        .child(
            fox::label(d.app.text_fn("高级设置"))
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(1),
        )
        .child(fox::chevron(move || advanced_open.get(), 14.));

    let advanced_panel = when(
        move || advanced_open.get(),
        move || {
            fox::enter(
                fox::column()
                    .gap_2()
                    .pt_2()
                    .child(
                        form_grid(6)
                            .item(fox::grid_item().span_spec("3 s:2").child(paddle_limit(
                                d,
                                "每批文字框数",
                                "/provider/region_batch_size",
                                &[1, 2, 4, 8, 16, 32, 64],
                                move || defaults.batch_size_for(directml()),
                            )))
                            .item(fox::grid_item().span_spec("3 s:2").child(paddle_limit(
                                d,
                                "ONNX 线程数",
                                "/provider/threads",
                                &[1, 2, 4, 6, 8, 12, 16],
                                move || defaults.threads_for(directml()),
                            )))
                            .item(fox::grid_item().span_spec("3 s:2").child(idle_timeout(d))),
                    )
                    .child(note(d.app.text_fn(
                        "减小批量可降低内存占用。空闲释放后，下次识别需要重新加载模型。",
                    )))
                    .child(
                        d.toggle(
                            "复用 DirectML 显存缓冲池",
                            "/provider/directml_memory_arena",
                        )
                        .test_id("paddle-arena")
                        .disabled(move || !directml()),
                    )
                    .child(note(
                        d.app.text_fn("关闭缓冲池可减少显存占用，但识别会变慢。"),
                    )),
                180.,
                -6.,
            )
        },
    );

    fox::inset_group()
        .gap_2()
        .child(
            fox::space()
                .justify(fox::Justify::SpaceBetween)
                .nowrap()
                .child(fox::label(d.app.text_fn("性能与内存")).font_weight(FontWeight::SEMIBOLD))
                .child(custom_badge),
        )
        .child(preset_bar)
        .child(note(summary).test_id("paddle-preset-summary"))
        .child(fox::divider())
        .child(advanced_toggle)
        .child(advanced_panel)
}

fn provider(editor: Editor, d: Draft) -> View {
    let installer = editor.installer;
    match d.text("/provider/kind").as_str() {
        "windows_media_ocr" => fox::column()
            .child(d.optional("语言代码（留空使用系统语言）", "/provider/language_tag")),
        "paddle_ocr_onnx" => fox::column()
            .child(d.field("PaddleOCR 模型目录", "/provider/model_dir"))
            .child(note(move || {
                // Invalidate the file check on completion, without probing on every progress event.
                if installer.running.get() && installer.dir.get() == model_dir(d) {
                    return String::new();
                }
                let dir = model_dir(d);
                match PaddleOcrOnnx::check_model_dir(&dir) {
                    Ok(status) if status.models_ready() && paddle_runtime_present(&dir) => d
                        .app
                        .message("模型与 ONNX Runtime 已就绪 · {}", &[&dir.display()]),
                    Ok(status) if status.models_ready() => {
                        d.app.text("模型文件已就绪，缺少 ONNX Runtime")
                    }
                    Ok(status) => d.app.message(
                        "缺少文件  {}",
                        &[&status.missing_files.join(&d.app.text("、"))],
                    ),
                    Err(e) => d.app.describe(&e),
                }
            }))
            .child(
                fox::space()
                    .size(fox::SpaceSize::Small)
                    .nowrap()
                    .child(
                        fox::btn(
                            move || {
                                if installer.running.get() {
                                    editor.app.text("正在安装…")
                                } else {
                                    editor.app.text("安装 PP-OCRv5")
                                }
                            },
                            move || installer.start(editor, d),
                        )
                        .test_id("install-paddle")
                        .disabled(move || {
                            installer.running.get()
                                || !PADDLE_BUNDLED && !cfg!(all(windows, target_arch = "x86_64"))
                        }),
                    )
                    .child(
                        note(move || installer.message(d.app, &model_dir(d)))
                            .test_id("paddle-install-status")
                            .flex_1()
                            .min_w(px(0.)),
                    ),
            )
            .child(d.toggle("使用 DirectML 加速", "/provider/use_directml"))
            .child(note(d.app.text_fn(
                "Windows 发行包已包含支持 DirectML 的 ONNX Runtime。",
            )))
            .child(
                d.toggle("启动时预加载模型", "/provider/preload")
                    .test_id("paddle-preload")
                    .disabled(move || d.get("/enabled") != true),
            )
            .child(note(move || preload_status(d)).test_id("paddle-preload-status"))
            .child(paddle_performance(d)),
        "vision_llm" => fox::column()
            .child(editor.model_pick(d, "/provider/model_profile_id", true))
            .child(d.optional("识别提示词", "/provider/prompt_override"))
            .child(d.toggle("请求文字坐标", "/provider/request_bbox_json")),
        "generic_http" => fox::column()
            .gap_2()
            .child(
                form_grid(24)
                    .item(
                        fox::grid_item()
                            .span_spec("16 s:18")
                            .child(d.field("HTTP 端点", "/provider/endpoint")),
                    )
                    .item(
                        fox::grid_item()
                            .span_spec("8 s:6")
                            .child(d.field("方法", "/provider/method")),
                    ),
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
                form_grid(fox::Responsive::new(1).s(2))
                    .item(
                        fox::grid_item()
                            .child(d.field("文字 JSONPath", "/provider/text_json_path")),
                    )
                    .item(
                        fox::grid_item()
                            .child(d.optional("坐标 JSONPath", "/provider/bbox_json_path")),
                    ),
            )
            .child(d.choose("HTTP 版本", "/provider/http_compat/version", models::HTTP))
            .child(d.optional("代理地址", "/provider/http_compat/proxy_url"))
            .child(
                form_grid(2)
                    .item(fox::grid_item().child(d.number(
                        "连接超时（ms）",
                        "/provider/http_compat/connect_timeout_ms",
                        1,
                        600000,
                    )))
                    .item(fox::grid_item().child(d.number(
                        "首字节超时（ms）",
                        "/provider/http_compat/first_byte_timeout_ms",
                        1,
                        600000,
                    ))),
            )
            .child(d.toggle(
                "HTTP/2 失败时回退到 HTTP/1.1",
                "/provider/http_compat/fallback_to_http1_1",
            )),
        _ => fox::column().child(note(d.app.text_fn("OneOCR 仅提供本机探测"))),
    }
}

fn source_form(editor: Editor, d: Draft) -> View {
    let current = move || d.id() == editor.default_ocr.get();
    let remove_from_chain = move || editor.chain.update(|v| v.retain(|id| *id != d.id()));
    let enabled = fox::toggle(
        editor.app.text_fn("启用"),
        move || d.get("/enabled") == true,
        move || {
            let enabled = d.get("/enabled") != true;
            d.put("/enabled", enabled);
            if !enabled {
                remove_from_chain();
            }
        },
    )
    .flex_shrink_0()
    .disabled(current);
    let append = fox::btn(editor.app.text_fn("加入回退链"), move || {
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
            tool(Icon::Trash, editor.app.text_fn("删除来源"), move || {
                remove_from_chain();
                editor.ocr.remove(d);
            })
            .disabled(current)
        },
    );
    fox::column()
        .gap_2()
        .child(
            fox::flex()
                .size(fox::SpaceSize::Small)
                .align(fox::Align::End)
                .child(d.field("来源名称", "/name").min_w(px(136.)))
                .child(enabled)
                .child(append)
                .child(remove),
        )
        .child(provider(editor, d))
}

pub(super) fn ocr(editor: Editor) -> fox::Flex {
    use foxgloss_core::ocr::{HttpOcrPayloadMode, OcrProfile, OcrProviderConfig};
    let sources = editor.ocr;
    let add_vision = fox::btn(editor.app.text_fn("新增视觉模型源"), move || {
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
    let add_http = fox::btn(editor.app.text_fn("新增 HTTP 源"), move || {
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
    fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Large)
        .child(chain(editor))
        .child(
            fox::space()
                .size(fox::SpaceSize::Small)
                .child(sources.pick("OCR 配置").min_w(px(164.)))
                .child(
                    fox::space()
                        .size(fox::SpaceSize::Small)
                        .nowrap()
                        .flex_shrink_0()
                        .child(add_vision)
                        .child(add_http),
                ),
        )
        .child(sources.form(move |d| source_form(editor, d)))
        .child(
            fox::divider()
                .title(editor.app.text_fn("本机环境探测"))
                .title_placement(fox::TitlePlacement::Left),
        )
        .child(local_status(editor.app))
}

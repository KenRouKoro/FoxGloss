use super::*;
use foxgloss_core::{config::ActionId, reasoning::ReasoningMode};
use nsh_base::{SelectEvent, SelectItem};
use nsh_core::{TouchEvent, TouchPhase};

fn picker(
    panel: Translation,
    label: &'static str,
    options: impl Fn() -> Vec<(String, String)> + 'static,
    value: Signal<String>,
    choose: impl Fn(String) + 'static,
) -> impl IntoElement {
    fox::gated_pick(
        label,
        move || {
            options()
                .into_iter()
                .map(|(k, v)| SelectItem::new(k, v))
                .collect()
        },
        move || value.get(),
        choose,
    )
    .on_open_change(move |e: &SelectEvent| {
        if let SelectEvent::OpenChange(open, _) = e {
            panel.surface.popup(*open);
        }
    })
}

fn agent(app: AppStore, p: Translation) -> impl IntoElement {
    picker(
        p,
        "翻译 Agent",
        move || {
            app.config.with(|c| {
                c.agent_profiles
                    .iter()
                    .map(|a| (a.id.clone(), a.name.clone()))
                    .collect()
            })
        },
        p.agent,
        move |id| {
            p.agent.set(id);
            p.mode.set(None);
            p.translate(app);
        },
    )
}

pub(super) const LANGUAGES: &[(&str, &str)] = &[
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en", "英语"),
    ("ja", "日语"),
    ("ko", "韩语"),
    ("fr", "法语"),
    ("de", "德语"),
    ("es", "西班牙语"),
    ("ru", "俄语"),
];

fn language(app: AppStore, p: Translation) -> View {
    view().w(px(106.)).child(picker(
        p,
        "目标语言",
        || {
            LANGUAGES
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        },
        p.language,
        move |v| {
            p.language.set(v);
            p.translate(app);
        },
    ))
}

fn pin(surface: Surface) -> impl IntoElement {
    fox::icon_segment(
        Icon::Layers,
        "固定窗口",
        move || surface.pinned.get(),
        move || surface.pin(),
    )
    .size(px(28.))
    .test_id("pin")
}

fn copy(app: AppStore, p: Translation) -> impl IntoElement {
    let copied = move || p.copied.get();
    primary(
        move || {
            if copied() {
                "已复制"
            } else {
                "复制译文"
            }
        },
        glyph(Icon::Copy, Icon::Checkmark, copied),
        move || p.copy(app, false),
    )
    .test_id("copy-translation")
    .disabled(move || p.output.with(String::is_empty))
}

fn badge(content: impl IntoReactive<SharedString>) -> View {
    fox::surface_motion(view())
        .px(px(5.))
        .py(px(3.))
        .bg(|| role("inset"))
        .child(
            fox::label(content)
                .font_family(fox::MONO)
                .text_size(px(11.))
                .text_color(|| role("body"))
                .number_of_lines(1),
        )
}

fn result(app: AppStore, p: Translation) -> View {
    scroller(
        "译文滚动条",
        fox::column()
            .child(when(
                move || p.reasoning(app).1,
                move || {
                    fox::column()
                        .child(
                            fox::action(move || p.show_thoughts.update(|v| *v = !*v))
                                .justify_start()
                                .self_start()
                                .child(fox::chevron(move || p.show_thoughts.get(), 14.))
                                .child(fox::label("思考过程")),
                        )
                        .child(when(p.show_thoughts, move || {
                            fox::enter(view(), 180., 6.)
                                .child(fox::sub(move || p.thoughts.get()).selectable(true))
                        }))
                },
            ))
            .child(error(p.error))
            .child(when(
                move || !p.error.get().is_empty() && p.agent.get().is_empty(),
                move || fox::btn("打开设置", move || app.settings()).self_start(),
            ))
            .child(when(
                move || !p.status.get().is_empty(),
                move || fox::sub(move || p.status.get()),
            ))
            .child(
                text(move || p.output.get())
                    .test_id("translation")
                    .selectable(true)
                    .text_size(px(16.))
                    .font_family(fox::SANS)
                    .text_color(|| role("ink")),
            ),
    )
}

fn source(p: Translation, title: &'static str) -> Input {
    fox::field(
        "输入或粘贴原文",
        move || p.source.get(),
        move |s| p.source.set(s.into()),
    )
    .label(title)
    .test_id("original")
    .on_context_menu(move |_: &ContextMenuEvent| p.surface.editing(true))
    .on_selection_change(move |_: &Selection| p.surface.editing(false))
    .on_blur(move || p.surface.editing(false))
}

fn panel(p: Translation) -> View {
    fox::enter(paper(), 180., 6.).on_touch(move |e: &TouchEvent| {
        if e.phase == TouchPhase::End {
            p.surface.editing(false);
        }
    })
}

fn footer() -> View {
    fox::surface_motion(fox::row())
        .h(px(46.))
        .flex_shrink_0()
        .px_2()
        .gap(px(6.))
        .border_t(fox::hairline)
        .border_color(|| role("divider"))
        .bg(|| role("subtle"))
}

pub(crate) fn quick(app: AppStore) -> View {
    let p = app.quick;
    let running = move || p.stage.get() == Stage::Translating;
    let action = move || {
        if running() {
            "停止生成"
        } else {
            "重新翻译"
        }
    };
    let thinking = move || p.reasoning(app).0 == ReasoningMode::Enabled;
    let top = header()
        .child(view().w(px(120.)).child(agent(app, p)))
        .child(when(
            move || !p.protocol.get().is_empty(),
            move || badge(move || p.protocol.get()),
        ))
        .child(badge(move || match p.reasoning(app).0 {
            ReasoningMode::Enabled if running() && p.output.with(String::is_empty) => "思考中",
            ReasoningMode::Enabled => "推理",
            ReasoningMode::Disabled => "非推理",
            ReasoningMode::Inherit => "默认",
        }))
        .child(view().flex_1())
        .child(pin(p.surface))
        .child(
            fox::action(move || {
                if running() {
                    p.stop()
                } else {
                    p.translate(app)
                }
            })
            .size(px(28.))
            .px_0()
            .accessibility_label(move || Some(SharedString::from(action())))
            .tooltip(fox::hint(action))
            .child(glyph(Icon::Refresh, Icon::Stop, running)),
        )
        .child(close(p.surface));
    let original = fox::column()
        .gap_0()
        .child(
            fox::action(move || p.expanded.update(|v| *v = !*v))
                .test_id("expand-original")
                .accessibility_label("编辑原文")
                .justify_start()
                .child(fox::chevron(move || p.expanded.get(), 14.))
                .child(
                    fox::sub(move || {
                        if p.expanded.get() {
                            "原文".to_string()
                        } else {
                            p.source.with(|s| {
                                s.lines()
                                    .next()
                                    .unwrap_or_default()
                                    .chars()
                                    .take(90)
                                    .collect::<String>()
                            })
                        }
                    })
                    .flex_1()
                    .number_of_lines(1),
                ),
        )
        .child(when(p.expanded, move || {
            fox::enter(view(), 180., 6.).px_2().child(fox::field_box(
                source(p, "原文")
                    .auto_focus(true)
                    .submit_behavior(SubmitBehavior::Submit)
                    .on_submit(move |_: &str| p.translate(app)),
            ))
        }));
    panel(p)
        .child(top)
        .child(original)
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .pl_3()
                .py_2()
                .child(result(app, p)),
        )
        .child(
            footer().child(copy(app, p)).child(language(app, p)).child(
                fox::toggle("推理重译", thinking, move || {
                    p.mode.set(Some(if thinking() {
                        ReasoningMode::Disabled
                    } else {
                        ReasoningMode::Enabled
                    }));
                    p.translate(app);
                })
                .flex_1()
                .tooltip(fox::hint("切换推理模式并重新翻译")),
            ),
        )
}

pub(crate) fn screenshot(app: AppStore) -> View {
    let p = app.photo;
    cleanup(move || {
        p.capture.try_with(|v| *v = None);
        p.document.try_with(|v| *v = None);
    });
    let mode = fox::segments(|| 2, move || usize::from(p.overlay.get()))
        .w(px(232.))
        .child(fox::segment_tab(
            "提字翻译",
            move || !p.overlay.get(),
            move || {
                if p.overlay.get_untracked() {
                    p.overlay.set(false);
                    if p.document.with(|d| d.is_some()) {
                        p.translate(app);
                    } else if p.stage.get_untracked() == Stage::Idle {
                        p.recognize(app, None);
                    }
                }
            },
        ))
        .child(
            fox::segment_tab(
                "原图覆写（二期）",
                move || p.overlay.get(),
                move || app.dispatch(ActionId::ScreenshotOverlayTranslate),
            )
            .test_id("overlay-mode")
            .disabled(true)
            .tooltip(fox::hint("原图覆写将在二期提供")),
        );
    let ocr = picker(
        p,
        "OCR 源",
        move || {
            app.config.with(|c| {
                c.ocr
                    .profiles
                    .iter()
                    .filter(|o| o.enabled)
                    .map(|o| (o.id.clone(), o.name.clone()))
                    .collect()
            })
        },
        p.ocr_id,
        move |v| p.recognize(app, Some(v)),
    );
    let top = header()
        .child(mode)
        .child(view().flex_1().min_w(px(0.)).child(ocr))
        .child(view().w(px(12.)))
        .child(view().flex_1().min_w(px(0.)).child(agent(app, p)))
        .child(pin(p.surface))
        .child(tool(Icon::Image, "重新截图", move || {
            app.dispatch(ActionId::ScreenshotTextTranslate)
        }))
        .child(close(p.surface));
    let busy = move || p.stage.get() == Stage::Recognizing;
    on_key_with(
        "ctrl+enter",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| p.translate(app),
    );
    let wide = signal(false);
    let body = move || {
        fox::column()
            .flex_1()
            .min_h(px(0.))
            .p_3()
            .gap_3()
            .on_layout(move |b: &Bounds<Points>| wide.set(b.size.width.0 >= 720.))
            .style_when(wide, |s| s.flex_row())
            .child(
                fox::column()
                    .flex_1()
                    .min_h(px(0.))
                    .child(fox::sub("原文   Ctrl+Enter 重译"))
                    .child(
                        fox::field_box(
                            source(p, "OCR 原文")
                                .multiline(true)
                                .submit_behavior(SubmitBehavior::Newline)
                                .readonly(busy)
                                .h_full()
                                .py_2()
                                .pr_3(),
                        )
                        .flex_1()
                        .min_h(px(0.)),
                    ),
            )
            .child(
                fox::column()
                    .flex_1()
                    .min_h(px(0.))
                    .child(fox::sub("译文"))
                    .child(result(app, p)),
            )
    };
    panel(p)
        .child(top)
        .child(
            when(p.overlay, move || {
                fox::inset_group()
                    .m_3()
                    .child(fox::label("原图覆写将在二期提供"))
                    .child(result(app, p))
                    .flex_1()
            })
            .otherwise(body),
        )
        .child(when(
            move || !p.overlay.get(),
            move || {
                footer()
                    .child(copy(app, p))
                    .child(
                        fox::btn("复制原文", move || p.copy(app, true))
                            .disabled(move || p.source.with(String::is_empty)),
                    )
                    .child(view().flex_1())
                    .child(language(app, p))
                    .child(fox::secondary("重译", move || p.translate(app)).disabled(busy))
            },
        ))
}

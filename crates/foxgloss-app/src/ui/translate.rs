use super::*;
use foxgloss_core::{config::ActionId, reasoning::ReasoningMode};
use nsh_base::{SelectEvent, SelectItem};
use nsh_core::{TouchEvent, TouchPhase, geometry::Axis};

fn picker(
    app: AppStore,
    panel: Translation,
    label: &'static str,
    options: impl Fn() -> Vec<(String, String)> + 'static,
    value: Signal<String>,
    choose: impl Fn(String) + 'static,
) -> impl IntoElement {
    fox::gated_pick(
        app.text_fn(label),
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
        app,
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

fn language(app: AppStore, p: Translation, width: Memo<f32>) -> View {
    view()
        .w(move || px(width.get()))
        .flex_shrink_0()
        .child(picker(
            app,
            p,
            "目标语言",
            move || {
                crate::i18n::LANGUAGES
                    .iter()
                    .map(|(k, v)| (k.to_string(), app.text(v)))
                    .collect()
            },
            p.language,
            move |v| {
                p.language.set(v);
                p.translate(app);
            },
        ))
}

fn pin(app: AppStore, surface: Surface) -> impl IntoElement {
    fox::icon_segment(
        Icon::Layers,
        app.text_fn("固定窗口"),
        move || surface.pinned.get(),
        move || surface.pin(),
    )
    .size(px(28.))
    .test_id("pin")
}

// Copy and confirmation share a slot so their labels cannot move adjacent controls.
fn copy_width(app: AppStore) -> Memo<f32> {
    computed(move || {
        let font = format!("600 {}px \"{}\"", 13. * font_scale(), fox::SANS);
        let text = ["复制译文", "已复制"]
            .iter()
            .map(|label| measure_text(&font, &app.text(label)).0)
            .fold(0_f32, f32::max);
        // 16pt icon, 6pt gap, 16pt padding and a small margin for glyph rounding.
        (text.ceil() + 42.).max(96.)
    })
}

fn copy(
    app: AppStore,
    p: Translation,
    width: Memo<f32>,
    compact: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let copied = move || p.copied.get();
    primary(
        move || {
            if copied() {
                app.text("已复制")
            } else {
                app.text("复制译文")
            }
        },
        compact,
        glyph(Icon::Copy, Icon::Checkmark, copied),
        move || p.copy(app, false),
    )
    .test_id("copy-translation")
    .w(move || px(if compact() { 36. } else { width.get() }))
    .flex_shrink_0()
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

const SCREENSHOT_MIN_WINDOW_HEIGHT: f32 = 380.;
const SCREENSHOT_CHROME_HEIGHT: f32 = 112.;
const SCREENSHOT_SPLIT_HANDLE_HEIGHT: f32 = 4.;
const SCREENSHOT_PANE_MIN_HEIGHT: f32 = 100.;
const TEXT_LINE_HEIGHT: f32 = 20.;

fn estimated_line_count(text: &str, width: f32) -> usize {
    let columns = (width / 7.).floor().max(20.) as usize;
    text.lines()
        .map(|line| {
            let units = line.chars().fold(0usize, |sum, c| {
                sum + usize::from(matches!(
                    c,
                    '\u{1100}'..='\u{11ff}'
                        | '\u{2e80}'..='\u{9fff}'
                        | '\u{ac00}'..='\u{d7ff}'
                        | '\u{f900}'..='\u{faff}'
                        | '\u{fe30}'..='\u{fe6f}'
                        | '\u{ff00}'..='\u{ffef}'
                )) + 1
            });
            units.max(1).div_ceil(columns)
        })
        .sum::<usize>()
        .max(1)
}

fn screenshot_pane_sizes(p: Translation, width: Points) -> (f32, f32) {
    let text_width = (width.0 - 48.).max(240.);
    let source_lines = estimated_line_count(&p.source.get(), text_width);
    let output_lines = estimated_line_count(&p.output.get(), text_width);
    let source_content = 42. + source_lines as f32 * TEXT_LINE_HEIGHT;
    let output_content = 42. + output_lines as f32 * TEXT_LINE_HEIGHT;
    let base = source_content
        .max(output_content)
        .max(SCREENSHOT_PANE_MIN_HEIGHT);
    let thoughts = if p.show_thoughts.get() {
        let lines = estimated_line_count(&p.thoughts.get(), text_width);
        (28. + lines as f32 * 18.).min(240.)
    } else {
        0.
    };
    (base, base + thoughts)
}

fn result_body(app: AppStore, p: Translation) -> fox::Flex {
    let thoughts_scroll = element_ref();
    p.thoughts_scroll.replace(Some(thoughts_scroll));
    cleanup(move || {
        p.thoughts_scroll.replace(None);
    });
    effect(move || {
        p.thoughts.get();
        if p.show_thoughts.get() {
            p.scroll_thoughts();
        }
    });
    fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Small)
        .child(when(
            move || p.reasoning(app).1 && !p.thoughts.with(String::is_empty),
            move || {
                fox::flex()
                    .vertical()
                    .nowrap()
                    .size(fox::SpaceSize::Small)
                    .child(
                        fox::action(move || p.show_thoughts.update(|v| *v = !*v))
                            .justify_start()
                            .self_start()
                            .child(fox::chevron(move || p.show_thoughts.get(), 14.))
                            .child(fox::label(app.text_fn("思考过程"))),
                    )
                    .child(when(p.show_thoughts, move || {
                        fox::enter(view(), 180., 6.).child(
                            scroll()
                                .element_ref(&thoughts_scroll)
                                .max_h(px(240.))
                                .min_h(px(0.))
                                .child(fox::sub(move || p.thoughts.get()).selectable(true)),
                        )
                    }))
            },
        ))
        .child(error(app, p))
        .child(when(
            move || p.error.with(Option::is_some) && p.agent.get().is_empty(),
            move || fox::btn(app.text_fn("打开设置"), move || app.settings()).self_start(),
        ))
        .child(when(
            move || p.stage.get() == Stage::Thinking || !p.status.get().is_empty(),
            move || {
                fox::sub(move || {
                    if p.stage.get() == Stage::Thinking {
                        app.text("正在思考")
                    } else {
                        app.text(p.status.get())
                    }
                })
            },
        ))
        .child(
            fox::label(move || p.output.get())
                .test_id("translation")
                .selectable(true)
                .text_color(|| role("ink")),
        )
}

fn result(app: AppStore, p: Translation, padded_left: bool) -> fox::LayoutContent {
    fox::layout_content()
        .padded(false)
        .scroll(fox::ScrollMode::Adaptive)
        .content_style(move |v| {
            if padded_left {
                v.px_4().py_2()
            } else {
                v.pr_3()
            }
        })
        .child(result_body(app, p))
}

fn source(app: AppStore, p: Translation, title: &'static str) -> Input {
    fox::field(
        app.text_fn("输入或粘贴原文"),
        move || p.source.get(),
        move |s| p.source.set(s.into()),
    )
    .label(app.text_fn(title))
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

pub(crate) fn quick(app: AppStore) -> View {
    let p = app.quick;
    let running = move || matches!(p.stage.get(), Stage::Translating | Stage::Thinking);
    let action = move || {
        if running() {
            app.text("停止生成")
        } else {
            app.text("重新翻译")
        }
    };
    let thinking = move || p.reasoning(app).0 == ReasoningMode::Enabled;
    let top = fox::space()
        .size(4.)
        .nowrap()
        .flex_1()
        .child(view().w(px(120.)).child(agent(app, p)))
        .child(when(
            move || !p.protocol.get().is_empty(),
            move || badge(move || p.protocol.get()),
        ))
        .child(badge(move || match p.reasoning(app).0 {
            ReasoningMode::Enabled => app.text("推理"),
            ReasoningMode::Disabled => app.text("非推理"),
            ReasoningMode::Inherit => app.text("默认"),
        }))
        .child(fox::spacer())
        .child(pin(app, p.surface))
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
        .child(close(p.surface, app.text_fn("关闭")));
    let original = fox::flex()
        .vertical()
        .nowrap()
        .size(0.)
        .px_2()
        .flex_shrink_0()
        .child(
            fox::action(move || p.expanded.update(|v| *v = !*v))
                .test_id("expand-original")
                .accessibility_label(move || Some(SharedString::from(app.text("编辑原文"))))
                .justify_start()
                .child(fox::chevron(move || p.expanded.get(), 14.))
                .child(
                    fox::sub(move || {
                        if p.expanded.get() {
                            app.text("原文")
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
                source(app, p, "原文")
                    .auto_focus(true)
                    .submit_behavior(SubmitBehavior::Submit)
                    .on_submit(move |_: &str| p.translate(app)),
            ))
        }));
    let copy_width = copy_width(app);
    let preferred = computed(move || language_width(app));
    let required = computed(move || {
        let font = format!("{}px \"{}\"", 13. * font_scale(), fox::SANS);
        let toggle = measure_text(&font, &app.text("推理重译")).0.ceil() + 64.;
        // Window frame, footer insets and two 8pt gaps.
        52. + preferred.get() + toggle
    });
    let compact = move || window().width.0 < required.get() + copy_width.get();
    let compact_toggle = move || window().width.0 < required.get() + 36.;
    let lang_width = computed(move || {
        if compact_toggle() {
            // Fill the space between the two 36pt icon buttons.
            (window().width.0 - 52. - 72.).max(106.)
        } else {
            preferred.get()
        }
    });
    let toggle_reasoning = move || {
        p.mode.set(Some(if thinking() {
            ReasoningMode::Disabled
        } else {
            ReasoningMode::Enabled
        }));
        p.translate(app);
    };
    panel(p)
        .child(header(top))
        .child(original)
        .child(when(move || !p.expanded.get(), fox::divider))
        .child(result(app, p, true))
        .child(
            fox::layout_footer().bordered().child(
                fox::space()
                    .size(fox::SpaceSize::Small)
                    .nowrap()
                    .flex_1()
                    .child(copy(app, p, copy_width, compact))
                    .child(language(app, p, lang_width))
                    .child(
                        when(compact_toggle, move || {
                            fox::icon_segment(
                                Icon::Sparkles,
                                app.text_fn("推理重译"),
                                thinking,
                                toggle_reasoning,
                            )
                            .w(px(36.))
                            .h(px(30.))
                            .test_id("reasoning-toggle")
                            .tooltip(fox::hint(app.text_fn("切换推理模式并重新翻译")))
                        })
                        .otherwise(move || {
                            fox::toggle(app.text_fn("推理重译"), thinking, toggle_reasoning)
                                .flex_1()
                                .test_id("reasoning-toggle")
                                .tooltip(fox::hint(app.text_fn("切换推理模式并重新翻译")))
                        }),
                    ),
            ),
        )
}

pub(crate) fn screenshot(app: AppStore) -> View {
    let p = app.photo;
    cleanup(move || {
        p.capture.try_with(|v| *v = None);
        p.document.try_with(|v| *v = None);
    });
    // Keep 96pt for the agent, plus 36pt of insets and four 8pt gaps.
    const RESERVED: f32 = 96. + 36. + 4. * 8.;
    let preferred = computed(move || language_width(app));
    let lang_width = computed(move || {
        let available = window().width.0 - RESERVED - 36. - 30. - 28.;
        preferred.get().min(available.max(106.))
    });
    let copy_width = copy_width(app);
    let thresholds = computed(move || {
        let font = format!("600 {}px \"{}\"", 13. * font_scale(), fox::SANS);
        let button = |label| {
            let label = app.text(label);
            (measure_text(&font, &label).0 + 0.26 * label.chars().count() as f32).ceil() + 22.
        };
        let base = RESERVED + lang_width.get() + button("复制原文");
        (
            base + copy_width.get() + 28.,
            base + copy_width.get() + button("重译"),
            base + 36. + 28.,
        )
    });
    let compact = move || window().width.0 < thresholds.get().0;
    let compact_retry = move || window().width.0 < thresholds.get().1;
    let compact_source = move || window().width.0 < thresholds.get().2;
    let mode_widths = computed(move || {
        let font = format!("500 {}px \"{}\"", 13. * font_scale(), fox::SANS);
        let pair = |first, second| {
            let width = |key| measure_text(&font, &app.text(key)).0.ceil();
            // Each tab has 8pt of padding and up to 4pt of border.
            2. * (width(first).max(width(second)) + 13.)
        };
        (pair("提字翻译", "原图覆写"), pair("提字模式", "覆写模式"))
    });
    // Leave room for the OCR selector, three tools, padding and gaps.
    let short_titles = move || window().width.0 < mode_widths.get().0 + 328.;
    let mode = fox::segments(|| 2, move || usize::from(p.overlay.get()))
        .w(move || {
            let (full, short) = mode_widths.get();
            let width = if short_titles() {
                short.max(180.)
            } else {
                full.max(if window().width.0 < 560. { 180. } else { 232. })
            };
            px(width.min((window().width.0 - 260.).max(180.)))
        })
        .child(
            fox::segment_tab(
                move || {
                    app.text(if short_titles() {
                        "提字模式"
                    } else {
                        "提字翻译"
                    })
                },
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
            )
            .tooltip(fox::hint(app.text_fn("提字翻译")))
            .accessibility_label(move || Some(app.text("提字翻译").into())),
        )
        .child(
            fox::segment_tab(
                move || {
                    app.text(if short_titles() {
                        "覆写模式"
                    } else {
                        "原图覆写"
                    })
                },
                move || p.overlay.get(),
                move || app.dispatch(ActionId::ScreenshotOverlayTranslate),
            )
            .accessibility_label(move || Some(app.text("原图覆写").into()))
            .tooltip(fox::hint(app.text_fn("原图覆写")))
            .test_id("overlay-mode")
            .disabled(true),
        );
    let ocr = picker(
        app,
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
    let top = fox::space()
        .size(4.)
        .nowrap()
        .flex_1()
        .child(mode)
        .child(
            view()
                .w(px(204.))
                .flex_shrink(1.)
                .min_w(px(116.))
                .ml_1()
                .child(ocr),
        )
        .child(fox::spacer())
        .child(pin(app, p.surface))
        .child(tool(Icon::Image, app.text_fn("重新截图"), move || {
            app.dispatch(ActionId::ScreenshotTextTranslate)
        }))
        .child(close(p.surface, app.text_fn("关闭")));
    let busy = move || p.stage.get() == Stage::Recognizing;
    on_key_with(
        "ctrl+enter",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| p.translate(app),
    );
    let make_source = move || {
        fox::flex()
            .vertical()
            .nowrap()
            .size(fox::SpaceSize::Small)
            .size_full()
            .min_h(px(0.))
            .child(fox::sub(app.text_fn("原文   Ctrl+Enter 重译")))
            .child(
                fox::field_box(
                    source(app, p, "OCR 原文")
                        .multiline(true)
                        .submit_behavior(SubmitBehavior::Newline)
                        .readonly(busy)
                        .h_full()
                        .py_2()
                        .pr_3(),
                )
                .flex_1()
                .min_h(px(0.)),
            )
    };
    let make_result = move || {
        fox::flex()
            .vertical()
            .nowrap()
            .size(fox::SpaceSize::Small)
            .size_full()
            .min_h(px(0.))
            .child(fox::sub(app.text_fn("译文")))
            .child(result(app, p, false))
    };
    let pane_width = signal(px(508.));
    effect(move || {
        let width = pane_width.get();
        let (source, result) = screenshot_pane_sizes(p, width);
        if !p.overlay.get() {
            p.surface.auto_resize(
                SCREENSHOT_MIN_WINDOW_HEIGHT.max(
                    SCREENSHOT_CHROME_HEIGHT + source + result + SCREENSHOT_SPLIT_HANDLE_HEIGHT,
                ),
            );
        }
    });
    let body = move || {
        view()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .px_4()
            .py_2()
            .on_layout(move |bounds: &Bounds<Points>| pane_width.set(bounds.size.width))
            .child(
                fox::split(Axis::Vertical)
                    .flex_1()
                    .child(
                        fox::split_pane()
                            .test_id("source-pane")
                            .size(move || px(screenshot_pane_sizes(p, pane_width.get()).0))
                            .min_size(px(72.))
                            .child(make_source().pb_2()),
                    )
                    .child(
                        fox::split_pane()
                            .test_id("result-pane")
                            .size(move || px(screenshot_pane_sizes(p, pane_width.get()).1))
                            .min_size(px(100.))
                            .child(make_result().pt_2()),
                    ),
            )
    };
    panel(p)
        .child(header(top))
        .child(
            when(p.overlay, move || {
                fox::inset_group()
                    .m_3()
                    .child(result(app, p, false))
                    .flex_1()
            })
            .otherwise(body),
        )
        .child(when(
            move || !p.overlay.get(),
            move || {
                fox::layout_footer().bordered().child(
                    fox::space()
                        .size(fox::SpaceSize::Small)
                        .nowrap()
                        .flex_1()
                        .child(copy(app, p, copy_width, compact))
                        .child(
                            when(compact_source, move || {
                                fox::tool(
                                    Icon::DocumentOutline,
                                    app.text_fn("复制原文"),
                                    move || p.copy(app, true),
                                )
                                .size(px(30.))
                                .test_id("copy-source")
                                .disabled(move || p.source.with(String::is_empty))
                            })
                            .otherwise(move || {
                                fox::btn(app.text_fn("复制原文"), move || p.copy(app, true))
                                    .test_id("copy-source")
                                    .disabled(move || p.source.with(String::is_empty))
                            }),
                        )
                        .child(view().flex_1().min_w(px(0.)).child(agent(app, p)))
                        .child(language(app, p, lang_width))
                        .child(
                            when(compact_retry, move || {
                                tool(Icon::Refresh, app.text_fn("重译"), move || {
                                    p.translate(app)
                                })
                                .test_id("retranslate")
                                .disabled(busy)
                            })
                            .otherwise(move || {
                                fox::secondary(app.text_fn("重译"), move || p.translate(app))
                                    .test_id("retranslate")
                                    .disabled(busy)
                            }),
                        ),
                )
            },
        ))
}

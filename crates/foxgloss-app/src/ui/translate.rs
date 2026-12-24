use super::*;
use crate::windows::{QUICK_MIN_SIZE, QUICK_SIZE};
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
const SCREENSHOT_PANE_MIN_HEIGHT: f32 = 100.;
const SPLIT_LINE: f32 = 1.;
const THOUGHT_ROWS: usize = 3;
const THOUGHT_LINE_HEIGHT: f32 = 18.;

// The native split handle overlaps the panes. Only its 1pt rule takes layout space.
fn screenshot_chrome_height() -> f32 {
    52. + 44. + 16. + 2. * fox::frame_width().0 + SPLIT_LINE
}

// Stream deltas are token fragments. Keep complete lines, including the unfinished last one.
fn recent_thoughts(text: &str) -> String {
    let mut tail: Vec<_> = text
        .lines()
        .rev()
        .filter(|line| !line.trim().is_empty())
        .take(THOUGHT_ROWS)
        .collect();
    tail.reverse();
    tail.join("\n")
}

fn thoughts(p: Translation) -> impl IntoElement {
    when(
        move || p.stage.get() == Stage::Thinking,
        move || {
            // Bottom-align wrapped lines as well. Long paragraphs never grow the live preview.
            view()
                .max_h(|| px(THOUGHT_ROWS as f32 * THOUGHT_LINE_HEIGHT * font_scale()))
                .overflow_hidden()
                .justify_end()
                .child(
                    fox::sub(move || p.thoughts.with(|s| recent_thoughts(s)))
                        .select_text()
                        .line_height(px(THOUGHT_LINE_HEIGHT))
                        .flex_shrink_0(),
                )
        },
    )
    .otherwise(move || {
        scroll().max_h(px(240.)).min_h(px(0.)).child(
            view()
                .selectable(true)
                .child(fox::sub(move || p.thoughts.get()).select_text()),
        )
    })
}

fn result_body(app: AppStore, p: Translation, output_bounds: Signal<Bounds<Points>>) -> fox::Flex {
    let output = view()
        .selectable(true)
        .flex_shrink_0()
        // The output's actual offset includes the disclosure even when collapsed, as well
        // as the reasoning preview, status, errors and the gaps between visible controls.
        .on_layout(move |b: &Bounds<Points>| output_bounds.set(*b))
        .child(
            fox::label(move || p.output.get())
                .test_id("translation")
                .select_text()
                .text_color(|| role("ink")),
        );
    fox::flex()
        .vertical()
        .nowrap()
        .flex_shrink_0()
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
                        fox::enter(view(), 180., 6.).child(thoughts(p))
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
                .select_text()
            },
        ))
        .child(output)
}

fn result(
    app: AppStore,
    p: Translation,
    output_bounds: Signal<Bounds<Points>>,
) -> fox::LayoutContent {
    fox::layout_content()
        .padded(false)
        .scroll(fox::ScrollMode::Adaptive)
        .child(result_body(app, p, output_bounds))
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

fn panel(p: Translation, viewport: Signal<Size<Points>>) -> View {
    // The app surface also hosts other windows. Measure this panel's own client area.
    fox::enter(paper(), 180., 6.)
        .on_layout(move |b: &Bounds<Points>| viewport.set(b.size))
        .on_touch(move |e: &TouchEvent| {
            if e.phase == TouchPhase::End {
                p.surface.editing(false);
            }
        })
}

fn quick_body(app: AppStore, viewport: Signal<Size<Points>>) -> View {
    const LINE_HEIGHT: f32 = 20.;
    let p = app.quick;
    let output = signal(Bounds::<Points>::default());
    // The label keeps the same slot next to the chevron in both states.
    let preview_width = signal(px(0.));
    let wraps = computed(move || {
        p.source.with(|s| {
            if s.contains(['\n', '\r']) {
                return true;
            }
            let width = preview_width.get();
            let font = format!("{}px \"{}\"", 12. * font_scale(), fox::SANS);
            width.0 > 0. && measure_text(&font, s).ceil() > width
        })
    });
    let expanded = computed(move || p.source_expanded.get().unwrap_or_else(|| wraps.get()));
    let source_text = signal(px(0.));
    // Two 4pt insets, top frame and 2pt focus line.
    let field_insets = || 8. + fox::frame_width().0 + 2.;
    let field_height = computed(move || (source_text.get().0 + field_insets()).ceil().max(30.));
    // Header, footer and source disclosure. At the window minimum, use the
    // result's vertical padding for text so a line still fits below reasoning.
    let chrome = || 52. + 44. + 30. + 2. * fox::frame_width().0;
    let result_inset =
        move || px(((viewport.get().height.0 - QUICK_MIN_SIZE.height.0) / 2.).clamp(0., 8.));
    p.surface.fit_height(viewport, move || {
        if !expanded.get() {
            return Some(QUICK_SIZE.height.0);
        }
        let result = output.get();
        let height = chrome() + field_height.get() + 16. + result.origin.y.0 + result.size.height.0;
        Some(QUICK_SIZE.height.0.max(height.ceil()))
    });
    let visible_height = move || {
        let result = output.get();
        let available =
            viewport.get().height.0 - chrome() - 2. * result_inset().0 - result.origin.y.0;
        // When both texts overflow, share the space after the reasoning controls.
        // Keep two lines of source even at the manually resized window minimum.
        let limit = (available - result.size.height.0)
            .max(available / 2.)
            .max(2. * LINE_HEIGHT + field_insets());
        px(field_height.get().min(limit))
    };
    let original = fox::flex()
        .vertical()
        .nowrap()
        .size(0.)
        .px_2()
        .flex_shrink_0()
        .child(
            fox::action(move || p.source_expanded.set(Some(!expanded.get())))
                .test_id("expand-original")
                .accessibility_label(move || Some(SharedString::from(app.text("编辑原文"))))
                .justify_start()
                .child(fox::chevron(move || expanded.get(), 14.))
                .child(
                    fox::sub(move || {
                        if expanded.get() {
                            app.text("原文")
                        } else {
                            p.source
                                .with(|s| s.lines().next().unwrap_or_default().to_owned())
                        }
                    })
                    .flex_1()
                    .min_w(px(0.))
                    .on_layout(move |b: &Bounds<Points>| preview_width.set(b.size.width))
                    .number_of_lines(1),
                ),
        )
        .child(dynamic(move || {
            if !expanded.get() {
                return None;
            }
            let input = source(app, p, "原文")
                .multiline(true)
                .line_height(px(LINE_HEIGHT))
                .auto_focus(p.source_expanded.get_untracked() == Some(true))
                .on_focus(move || p.source_expanded.set(Some(true)))
                .on_content_size_change(move |size: &Size<Points>| source_text.set(size.height))
                .h(visible_height)
                .py_1()
                .pr_3()
                .submit_behavior(SubmitBehavior::Submit)
                .on_submit(move |_: &str| p.translate(app));
            // RichEdit would otherwise scroll to the end before the popup has grown.
            let input = if wraps.get_untracked() {
                input.selected_range((0, 0))
            } else {
                input
            };
            // Reusing a quick window must not reuse the previous native scroll offset.
            Some(
                fox::enter(view(), 180., 6.)
                    .key(p.source_revision.get().to_string())
                    .px_2()
                    .child(fox::field_box(input)),
            )
        }));
    view()
        .flex_1()
        .min_h(px(0.))
        .child(original)
        .child(when(move || !expanded.get(), fox::divider))
        .child(result(app, p, output).content_style(move |v| v.px_4().py(result_inset)))
}

pub(crate) fn quick(app: AppStore) -> View {
    let p = app.quick;
    let viewport = signal(QUICK_SIZE);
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
    let copy_width = copy_width(app);
    let preferred = computed(move || language_width(app));
    let required = computed(move || {
        let font = format!("{}px \"{}\"", 13. * font_scale(), fox::SANS);
        let toggle = measure_text(&font, &app.text("推理重译")).0.ceil() + 64.;
        // Window frame, footer insets and two 8pt gaps.
        52. + preferred.get() + toggle
    });
    let compact = move || viewport.get().width.0 < required.get() + copy_width.get();
    let compact_toggle = move || viewport.get().width.0 < required.get() + 36.;
    let lang_width = computed(move || {
        if compact_toggle() {
            // Fill the space between the two 36pt icon buttons.
            (viewport.get().width.0 - 52. - 72.).max(106.)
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
    panel(p, viewport)
        .child(header(top))
        .child(quick_body(app, viewport))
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
    let viewport = signal(size(px(540.), px(SCREENSHOT_MIN_WINDOW_HEIGHT)));
    cleanup(move || {
        p.capture.try_with(|v| *v = None);
        p.document.try_with(|v| *v = None);
    });
    // Keep 96pt for the agent, plus 36pt of insets and four 8pt gaps.
    const RESERVED: f32 = 96. + 36. + 4. * 8.;
    let preferred = computed(move || language_width(app));
    let lang_width = computed(move || {
        let available = viewport.get().width.0 - RESERVED - 36. - 30. - 28.;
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
    let compact = move || viewport.get().width.0 < thresholds.get().0;
    let compact_retry = move || viewport.get().width.0 < thresholds.get().1;
    let compact_source = move || viewport.get().width.0 < thresholds.get().2;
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
    let short_titles = move || viewport.get().width.0 < mode_widths.get().0 + 328.;
    let mode = fox::segments(|| 2, move || usize::from(p.overlay.get()))
        .w(move || {
            let (full, short) = mode_widths.get();
            let width = if short_titles() {
                short.max(180.)
            } else {
                full.max(if viewport.get().width.0 < 560. {
                    180.
                } else {
                    232.
                })
            };
            px(width.min((viewport.get().width.0 - 260.).max(180.)))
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
    let source_text = signal(px(0.));
    let caption = signal(px(18.));
    let output = signal(Bounds::<Points>::default());
    let merge_width = computed(move || {
        let font = format!("600 {}px \"{}\"", 13. * font_scale(), fox::SANS);
        let label = app.text("合并段落");
        (measure_text(&font, &label).0 + 0.26 * label.chars().count() as f32).ceil() + 24.
    });
    let make_source = move || {
        fox::flex()
            .vertical()
            .nowrap()
            .size(fox::SpaceSize::Small)
            .size_full()
            .min_h(px(0.))
            .child(
                view()
                    .flex_shrink_0()
                    .on_layout(move |b: &Bounds<Points>| caption.set(b.size.height))
                    .child(
                        fox::space()
                            .size(fox::SpaceSize::Small)
                            .nowrap()
                            .items_center()
                            .child(
                                fox::sub(app.text_fn("原文   Ctrl+Enter 重译"))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .number_of_lines(1),
                            )
                            .child(
                                view()
                                    .flex_shrink_0()
                                    .w(move || px(merge_width.get()))
                                    .child(
                                        fox::segment(
                                            app.text_fn("合并段落"),
                                            move || p.merge_paragraphs.get(),
                                            move || p.toggle_merge_paragraphs(app),
                                        )
                                        .h(px(26.))
                                        .test_id("merge-paragraphs")
                                        .accessibility_label(move || {
                                            Some(SharedString::from(app.text("合并段落")))
                                        })
                                        .tooltip(fox::hint(app.text_fn("合并自动换行的段落"))),
                                    ),
                            ),
                    ),
            )
            .child(
                fox::field_box(
                    source(app, p, "OCR 原文")
                        .multiline(true)
                        .on_content_size_change(move |size: &Size<Points>| {
                            source_text.set(size.height);
                        })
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
    let translated = move || result(app, p, output).content_style(|v| v.pr_3());
    let make_result = move || {
        fox::flex()
            .vertical()
            .nowrap()
            .size(fox::SpaceSize::Small)
            .size_full()
            .min_h(px(0.))
            .child(fox::sub(app.text_fn("译文")).flex_shrink_0())
            .child(translated())
    };
    p.surface.fit_height(viewport, move || {
        if p.overlay.get() {
            return None;
        }
        // The input reports its wrapped text only. Include both 8pt insets and its borders.
        let original = source_text.get().0 + 16. + fox::frame_width().0 + 2.;
        let result = output.get();
        let labels = 8. + caption.get().0 + fox::SpaceSize::Small.gaps().1.0;
        let pane = (labels + original.max(result.size.height.0))
            .ceil()
            .max(SCREENSHOT_PANE_MIN_HEIGHT);
        let height = screenshot_chrome_height() + pane * 2. + result.origin.y.0;
        Some(SCREENSHOT_MIN_WINDOW_HEIGHT.max(height.ceil()))
    });
    // Keep the extra controls at their full height even at the screen limit or after
    // a manual window resize. A dragged divider instead keeps the user's proportion.
    let split_ratio = signal(None::<f32>);
    let source_size = move || {
        let available = (viewport.get().height.0 - screenshot_chrome_height()).max(0.);
        let height = match split_ratio.get() {
            Some(ratio) => available * ratio,
            None => (available - output.get().origin.y.0) / 2.,
        };
        px(height
            .max(72.)
            .min((available - SCREENSHOT_PANE_MIN_HEIGHT).max(72.)))
    };
    let body = move || {
        view()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .px_4()
            .py_2()
            .child(
                fox::split(Axis::Vertical)
                    .flex_1()
                    .on_resize(move |sizes: &Vec<Points>| {
                        if let [top, bottom] = sizes.as_slice()
                            && top.0 + bottom.0 > 0.
                        {
                            split_ratio.set(Some(top.0 / (top.0 + bottom.0)));
                        }
                    })
                    .child(
                        fox::split_pane()
                            .test_id("source-pane")
                            .size(source_size)
                            .min_size(px(72.))
                            .child(make_source().pb_2()),
                    )
                    .child(
                        fox::split_pane()
                            .test_id("result-pane")
                            .min_size(px(SCREENSHOT_PANE_MIN_HEIGHT))
                            .child(make_result().pt_2()),
                    ),
            )
    };
    panel(p, viewport)
        .child(header(top))
        .child(
            when(p.overlay, move || {
                fox::inset_group().m_3().child(translated()).flex_1()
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

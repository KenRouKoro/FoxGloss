use super::*;

fn key_spec(e: &KeyEvent) -> Result<HotkeySpec, HotkeyError> {
    let m = e.modifiers;
    let modifiers = [
        (m.ctrl, KeyModifier::Ctrl),
        (m.alt, KeyModifier::Alt),
        (m.shift, KeyModifier::Shift),
        (m.cmd, KeyModifier::Super),
    ]
    .into_iter()
    .filter_map(|(down, k)| down.then_some(k))
    .collect();
    let name = if e.code.is_empty() {
        e.key.as_ref()
    } else {
        e.code.as_ref()
    };
    let key = name
        .strip_prefix("Key")
        .or_else(|| name.strip_prefix("Digit"))
        .or_else(|| name.strip_prefix("Arrow"))
        .unwrap_or(name);
    HotkeySpec::new(modifiers, if key == " " { "Space" } else { key })
}

fn bindings(app: AppStore) -> View {
    let available = signal(0_f32);
    let metrics = computed(move || {
        let font = format!("{}px \"{}\"", 13. * font_scale(), fox::SANS);
        let longest = ACTIONS
            .iter()
            .map(|(_, name)| measure_text(&font, &app.text(name)).0)
            .fold(0.0_f32, f32::max);
        let button = |text: &str| {
            (measure_text(&format!("600 {font}"), text).0 + text.chars().count() as f32 * 0.26)
                .ceil()
                + 22.
        };
        let longest_key = app.config.with(|c| {
            c.keybindings
                .bindings
                .values()
                .flatten()
                .map(|key| button(&key.to_string()))
                .fold(button(&app.text("未绑定")), f32::max)
        });
        let preferred = longest_key.clamp(120., 240.);
        let remaining = available.get() - longest.ceil() - button(&app.text("清空")) - 18.;
        let width = remaining.min(184.).max(preferred);
        (width, width < button(&app.text("请按组合键")))
    });
    let mut list = fox::flex().vertical().nowrap().size(fox::SpaceSize::Small);
    for (id, label) in ACTIONS {
        let recording = move || app.recording.get() == Some(id);
        let recording_area = element_ref();
        let title = move || {
            if recording() {
                app.text(if metrics.get().1 {
                    "按组合键"
                } else {
                    "请按组合键"
                })
            } else {
                app.config.with(|c| {
                    c.keybindings
                        .bindings
                        .get(&id)
                        .and_then(Option::as_ref)
                        .map(ToString::to_string)
                        .unwrap_or_else(|| app.text("未绑定"))
                })
            }
        };
        let conflict = move || app.hotkey_errors.with(|errors| errors.contains_key(&id));
        let row = fox::space()
            .size(fox::SpaceSize::Small)
            .nowrap()
            .child(fox::label(app.text_fn(label)).flex_1().min_w(px(0.)))
            .child(
                view()
                    .w(move || px(metrics.get().0))
                    .flex_shrink_0()
                    .element_ref(&recording_area)
                    .focusable(recording)
                    .capture_keys(move || {
                        if recording() {
                            KeyCapture::All
                        } else {
                            KeyCapture::None
                        }
                    })
                    .on_key_down(move |e: &KeyEvent| {
                        if recording() && !e.repeat {
                            match e.key.as_ref() {
                                "Control" | "Shift" | "Alt" | "Meta" => {}
                                "Escape" if e.modifiers == Default::default() => {
                                    app.recording.set(None)
                                }
                                _ => app.record(key_spec(e)),
                            }
                        }
                    })
                    .on_blur(move || {
                        if recording() {
                            app.recording.set(None);
                        }
                    })
                    .child(
                        fox::btn(title, move || {
                            app.recording.set(Some(id));
                            request_animation_frame(move |_| recording_area.focus());
                        })
                        .test_id(&format!("record-{id:?}"))
                        .tooltip(fox::hint(title).max_w(px(360.)))
                        .accessibility_label(move || {
                            Some(SharedString::from(
                                app.message("录制{}", &[&app.text(label)]),
                            ))
                        })
                        .style_when(conflict, |s| {
                            s.border_color(|| theme().destructive)
                                .text_color(|| theme().destructive)
                        }),
                    ),
            )
            .child(
                fox::btn(app.text_fn("清空"), move || {
                    app.recording.set(None);
                    let mut keys = app.config.get_untracked().keybindings;
                    keys.bindings.insert(id, None);
                    app.assign(keys);
                })
                .accessibility_label(move || {
                    Some(SharedString::from(
                        app.message("清空{}", &[&app.text(label)]),
                    ))
                }),
            );
        list = list.child(row).child(when(conflict, move || {
            note(move || {
                app.hotkey_errors
                    .with(|m| m.get(&id).map(|e| e.text(app)).unwrap_or_default())
            })
            .text_color(|| theme().destructive)
        }));
    }
    view()
        .min_w(px(0.))
        .on_layout(move |bounds: &Bounds<Points>| {
            available.set(bounds.size.width.0);
        })
        .child(
            list.child(fox::flex().justify(fox::Justify::End).child(fox::btn(
                app.text_fn("恢复默认快捷键"),
                move || {
                    app.recording.set(None);
                    app.assign(KeybindingsConfig::default());
                },
            ))),
        )
}

fn theme_controls(app: AppStore) -> fox::Flex {
    let choose = move |appearance| match app.change(|c| c.theme.appearance = appearance) {
        Ok(()) => match appearance {
            ThemeAppearance::System => set_color_scheme(Appearance::System),
            ThemeAppearance::Light => fox::appearance(false),
            ThemeAppearance::Dark => fox::appearance(true),
        },
        Err(e) => app.notice.set(e),
    };
    let borderless = move || app.config.with(|c| c.theme.frame == ThemeFrame::Borderless);
    let koro = move || app.config.with(|c| c.theme.palette == ThemePalette::Koro);
    let frame = move |f| match app.change(|c| c.theme.frame = f) {
        Ok(()) => {
            let frame = if f == ThemeFrame::Outlined {
                fox::Frame::Outlined
            } else {
                fox::Frame::Borderless
            };
            fox::animate_spacing(frame);
            fox::set_frame(frame);
        }
        Err(e) => app.notice.set(e),
    };
    let palette = move |p| match app.change(|c| c.theme.palette = p) {
        Ok(()) => fox::set_palette(if p == ThemePalette::Koro {
            fox::Palette::Koro
        } else {
            fox::Palette::Glacier
        }),
        Err(e) => app.notice.set(e),
    };
    fox::flex()
        .size(fox::SpaceSize::Small)
        .align(fox::Align::Center)
        .child(
            fox::space()
                .size(fox::SpaceSize::Small)
                .nowrap()
                .child(
                    fox::theme_toggle_with_titles(
                        dark,
                        move |d| {
                            choose(if d {
                                ThemeAppearance::Dark
                            } else {
                                ThemeAppearance::Light
                            })
                        },
                        app.text_fn("切换到明亮模式"),
                        app.text_fn("切换到暗黑模式"),
                    )
                    .test_id("theme"),
                )
                .child(fox::btn(app.text_fn("跟随系统"), move || {
                    choose(ThemeAppearance::System)
                })),
        )
        .child(
            fox::segments(|| 2, move || usize::from(borderless()))
                .flex_1()
                .min_w(|| px(160. * font_scale().max(1.)))
                .child(fox::segment_tab(
                    app.text_fn("描边"),
                    move || !borderless(),
                    move || frame(ThemeFrame::Outlined),
                ))
                .child(fox::segment_tab(
                    app.text_fn("无边框"),
                    borderless,
                    move || frame(ThemeFrame::Borderless),
                )),
        )
        .child(
            fox::segments(|| 2, move || usize::from(koro()))
                .flex_1()
                .min_w(|| px(112. * font_scale().max(1.)))
                .child(fox::segment_tab(
                    "Glacier",
                    move || !koro(),
                    move || palette(ThemePalette::Glacier),
                ))
                .child(fox::segment_tab("Koro", koro, move || {
                    palette(ThemePalette::Koro)
                })),
        )
}

pub(super) fn general(app: AppStore) -> fox::Flex {
    let save = move |result: Result<(), String>| app.notice.set(result.err().unwrap_or_default());
    let startup = move || app.config.with(|c| c.launch_at_startup);
    let picker_width = computed(move || language_width(app).clamp(184., 300.));
    let language_field = move || view().w(move || px(picker_width.get())).flex_shrink_0();
    let double_copy_width = computed(move || {
        let font = format!("{}px \"{}\"", 13. * font_scale(), fox::SANS);
        measure_text(&font, &app.text("仅双击 Ctrl+C 时翻译"))
            .0
            .ceil()
            + 64.
    });
    let ui_language = move || {
        app.config.with(|c| {
            serde_json::to_string(&c.ui_language)
                .expect("UI language is always serializable")
                .trim_matches('"')
                .to_owned()
        })
    };
    fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Large)
        .child(theme_controls(app))
        .child(
            fox::inset_group()
                .gap_2()
                .child(fox::toggle(
                    app.text_fn("开机自启"),
                    startup,
                    move || {
                        let enabled = !startup();
                        app.owner.run(move || {
                            spawn(async move {
                                match desktop::set_launch_at_login(enabled).await {
                                    Ok(()) => {
                                        if let Err(e) =
                                            app.change(|c| c.launch_at_startup = enabled)
                                        {
                                            app.notice.set(
                                                match desktop::set_launch_at_login(!enabled).await {
                                                    Ok(()) => e,
                                                    Err(undo) => app.message(
                                                        "{}，还原开机自启失败，{}",
                                                        &[&e, &undo],
                                                    ),
                                                },
                                            );
                                        }
                                    }
                                    Err(e) => app.notice.set(e.to_string()),
                                }
                            })
                        });
                    },
                ))
                .child(fox::toggle(
                    app.text_fn("剪贴板监听"),
                    move || app.config.with(|c| c.clipboard_watch.enabled),
                    move || app.dispatch(ActionId::ToggleClipboardWatch),
                ))
                .child(
                    fox::space()
                        .size(fox::SpaceSize::Small)
                        .justify(fox::Justify::End)
                        .child(
                            fox::toggle(
                                app.text_fn("仅双击 Ctrl+C 时翻译"),
                                move || app.config.with(|c| c.clipboard_watch.double_copy_enabled),
                                move || {
                                    save(app.change(|c| {
                                        c.clipboard_watch.double_copy_enabled =
                                            !c.clipboard_watch.double_copy_enabled
                                    }))
                                },
                            )
                            .flex_1()
                            .min_w(move || px(double_copy_width.get().min(360.))),
                        )
                        .child(
                            fox::number(
                                app.text_fn("双击间隔"),
                                || (100, 3000, 50),
                                move || {
                                    app.config
                                        .with(|c| c.clipboard_watch.double_copy_interval_ms as u32)
                                },
                                move |v| {
                                    save(app.change(|c| {
                                        c.clipboard_watch.double_copy_interval_ms = v.into()
                                    }))
                                },
                            )
                            .suffix(fox::unit("ms"))
                            .w(px(124.)),
                        ),
                )
                .child(
                    fox::toggle(
                        app.text_fn("截图识别后自动复制原文"),
                        move || app.config.with(|c| c.auto_copy_ocr_text),
                        move || save(app.change(|c| c.auto_copy_ocr_text = !c.auto_copy_ocr_text)),
                    )
                    .test_id("auto-copy-ocr"),
                )
                .child(
                    fox::toggle(
                        app.text_fn("合并段落"),
                        move || app.config.with(|c| c.merge_ocr_paragraphs),
                        move || {
                            let next = !app.config.with_untracked(|c| c.merge_ocr_paragraphs);
                            let result = app.change(|c| c.merge_ocr_paragraphs = next);
                            if result.is_ok() {
                                app.photo.merge_paragraphs.set(next);
                            }
                            save(result);
                        },
                    )
                    .test_id("setting-merge-paragraphs")
                    .tooltip(fox::hint(app.text_fn("合并自动换行的段落"))),
                )
                .child(
                    fox::space()
                        .size(fox::SpaceSize::Small)
                        .nowrap()
                        .child(fox::label(app.text_fn("界面语言")).flex_1().min_w(px(0.)))
                        .child(language_field().child(fox::pick(
                            app.text_fn("界面语言"),
                            move || app.language_options(),
                            ui_language,
                            move |value| {
                                let parsed =
                                    serde_json::from_str::<UiLanguage>(&format!("\"{value}\""))
                                        .unwrap_or_default();
                                save(app.change(|c| c.ui_language = parsed));
                            },
                        ))),
                )
                .child(fox::divider())
                .child(
                    fox::space()
                        .size(fox::SpaceSize::Small)
                        .nowrap()
                        .child(
                            fox::label(app.text_fn("默认目标语言"))
                                .flex_1()
                                .min_w(px(0.)),
                        )
                        .child(language_field().child(fox::pick(
                            app.text_fn("默认目标语言"),
                            move || {
                                crate::i18n::LANGUAGES
                                    .iter()
                                    .map(|(key, label)| (key.to_string(), app.text(label)))
                                    .collect()
                            },
                            move || app.config.with(|c| c.target_lang.clone()),
                            move |v| save(app.change(|c| c.target_lang = v)),
                        ))),
                ),
        )
        .child(
            fox::divider()
                .title(app.text_fn("全局快捷键"))
                .title_placement(fox::TitlePlacement::Left),
        )
        .child(bindings(app))
}

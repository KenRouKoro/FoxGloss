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
    let mut list = fox::column().gap_2();
    for (id, label) in ACTIONS {
        let recording = move || app.recording.get() == Some(id);
        let recording_area = element_ref();
        let title = move || {
            if recording() {
                "请按组合键".to_string()
            } else {
                app.config.with(|c| {
                    c.keybindings
                        .bindings
                        .get(&id)
                        .and_then(Option::as_ref)
                        .map(ToString::to_string)
                        .unwrap_or_else(|| "未绑定".into())
                })
            }
        };
        let conflict = move || app.hotkey_errors.with(|errors| errors.contains_key(&id));
        let row = fox::row()
            .child(fox::label(label).flex_1())
            .child(
                view()
                    .w(px(184.))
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
                        .accessibility_label(format!("录制{label}"))
                        .style_when(conflict, |s| {
                            s.border_color(|| theme().destructive)
                                .text_color(|| theme().destructive)
                        }),
                    ),
            )
            .child(
                fox::btn("清空", move || {
                    app.recording.set(None);
                    let mut keys = app.config.get_untracked().keybindings;
                    keys.bindings.insert(id, None);
                    app.assign(keys);
                })
                .accessibility_label(format!("清空{label}")),
            );
        list = list.child(row).child(when(conflict, move || {
            fox::sub(move || {
                app.hotkey_errors
                    .with(|m| m.get(&id).cloned().unwrap_or_default())
            })
            .text_color(|| theme().destructive)
        }));
    }
    list.child(
        fox::btn("恢复默认快捷键", move || {
            app.recording.set(None);
            app.assign(KeybindingsConfig::default());
        })
        .self_end(),
    )
}

fn theme_controls(app: AppStore) -> View {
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
    fox::row()
        .child(
            fox::theme_toggle(dark, move |d| {
                choose(if d {
                    ThemeAppearance::Dark
                } else {
                    ThemeAppearance::Light
                })
            })
            .test_id("theme"),
        )
        .child(fox::btn("跟随系统", move || {
            choose(ThemeAppearance::System)
        }))
        .child(
            fox::segments(|| 2, move || usize::from(borderless()))
                .flex_1()
                .child(fox::segment_tab(
                    "描边",
                    move || !borderless(),
                    move || frame(ThemeFrame::Outlined),
                ))
                .child(fox::segment_tab("无边框", borderless, move || {
                    frame(ThemeFrame::Borderless)
                })),
        )
        .child(
            fox::segments(|| 2, move || usize::from(koro()))
                .flex_1()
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

pub(super) fn general(app: AppStore) -> View {
    let save = move |result: Result<(), String>| app.notice.set(result.err().unwrap_or_default());
    let startup = move || app.config.with(|c| c.launch_at_startup);
    fox::column()
        .gap_3()
        .child(theme_controls(app))
        .child(
            fox::inset_group()
                .gap_1()
                .child(fox::toggle("开机自启", startup, move || {
                    let enabled = !startup();
                    app.owner.run(move || {
                        spawn(async move {
                            match desktop::set_launch_at_login(enabled).await {
                                Ok(()) => {
                                    if let Err(e) = app.change(|c| c.launch_at_startup = enabled) {
                                        app.notice.set(
                                            match desktop::set_launch_at_login(!enabled).await {
                                                Ok(()) => e,
                                                Err(undo) => {
                                                    format!("{e}，还原开机自启失败，{undo}")
                                                }
                                            },
                                        );
                                    }
                                }
                                Err(e) => app.notice.set(e.to_string()),
                            }
                        })
                    });
                }))
                .child(fox::toggle(
                    "剪贴板监听",
                    move || app.config.with(|c| c.clipboard_watch.enabled),
                    move || app.dispatch(ActionId::ToggleClipboardWatch),
                ))
                .child(
                    fox::row()
                        .child(
                            fox::toggle(
                                "仅双击 Ctrl+C 时翻译",
                                move || app.config.with(|c| c.clipboard_watch.double_copy_enabled),
                                move || {
                                    save(app.change(|c| {
                                        c.clipboard_watch.double_copy_enabled =
                                            !c.clipboard_watch.double_copy_enabled
                                    }))
                                },
                            )
                            .flex_1(),
                        )
                        .child(
                            fox::number(
                                "双击间隔",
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
                .child(fox::row().child(fox::label("默认目标语言").flex_1()).child(
                    view().w(px(150.)).child(fox::choose(
                        "默认目标语言",
                        super::super::translate::LANGUAGES,
                        move || app.config.with(|c| c.target_lang.clone()),
                        move |v| save(app.change(|c| c.target_lang = v)),
                    )),
                )),
        )
        .child(fox::label("全局快捷键").font_weight(FontWeight::SEMIBOLD))
        .child(bindings(app))
}

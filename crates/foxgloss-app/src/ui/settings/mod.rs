mod agents;
mod general;
mod models;
mod ocr;
mod profiles;

use super::*;
use crate::platform::ACTIONS;
use foxgloss_core::config::*;
use nsh_core::{element::desktop, geometry::Axis};
use profiles::{Draft, Editor, Status};
use serde_json::{Value, json};

const TABS: [(&str, Icon); 5] = [
    ("常规与快捷键", Icon::Settings),
    ("模型与传输", Icon::CloudUpload),
    ("翻译 Agent", Icon::Sparkles),
    ("OCR 引擎", Icon::Image),
    ("关于与许可", Icon::InformationCircle),
];
pub(crate) const ABOUT_TAB: usize = TABS.len() - 1;

const COLLAPSED_WIDTH: f32 = 48.;
const TAB_HEIGHT: f32 = 40.;

fn note(content: impl IntoReactive<SharedString>) -> Text {
    fox::sub(content).select_text()
}

fn form_grid(cols: impl Into<fox::Responsive<u16>>) -> fox::Grid {
    let (x, y) = fox::SpaceSize::Medium.gaps();
    fox::grid().cols(cols).x_gap(x.0).y_gap(y.0).items_end()
}

fn navigation(
    app: AppStore,
    tab: Signal<usize>,
    collapsed: Signal<bool>,
    status: Signal<Status>,
) -> fox::LayoutSider {
    // Give wrapped titles room for two lines without taking more width from the form.
    let nav_width = computed(move || {
        let font = format!("{}px \"{}\"", 13. * font_scale(), fox::SANS);
        let longest = TABS
            .iter()
            .map(|(label, _)| measure_text(&font, &app.text(label)).0)
            .fold(0.0_f32, f32::max);
        COLLAPSED_WIDTH + longest.ceil() + 24.
    });
    let tab_height = move || {
        let lines = if !collapsed.get() && nav_width.get() > 232. {
            2.
        } else {
            1.
        };
        px(TAB_HEIGHT.max((lines * 20. * font_scale() + 4.).ceil()))
    };
    let mut tabs = nsh_base::tabs()
        .orientation(Some(Axis::Vertical))
        .accessibility_label(move || Some(SharedString::from(app.text("设置分组"))));
    for (i, (label, icon)) in TABS.into_iter().enumerate() {
        let active = move || tab.get() == i;
        tabs = tabs.child(
            fox::control_motion(nsh_base::tab())
                .test_id(&format!("tab-{i}"))
                .accessibility_label(move || Some(SharedString::from(app.text(label))))
                .tooltip(fox::hint(app.text_fn(label)))
                .selected(active)
                .on_press(move || {
                    if tab.get_untracked() != i {
                        status.set(Status::Idle);
                        tab.set(i);
                    }
                })
                .flex_row()
                .items_center()
                .h(tab_height)
                .overflow_hidden()
                .bg(move || {
                    if active() {
                        role("inset")
                    } else if fox::borderless() {
                        role("subtle")
                    } else {
                        theme().card
                    }
                })
                .text_color(move || if active() { role("ink") } else { role("body") })
                .hover(|s| s.bg(|| role("plain-hover")))
                .active(|s| s.bg(|| role("press-tint")))
                .focus_visible(|s| s.inset_ring(px(2.)).inset_ring_color(|| theme().ring))
                .child(
                    view()
                        .w(px(COLLAPSED_WIDTH))
                        .flex_shrink_0()
                        .items_center()
                        .child(fox::icon(icon, 18.)),
                )
                .child(
                    fox::surface_motion(fox::label(app.text_fn(label)).number_of_lines(2))
                        .test_id(&format!("tab-label-{i}"))
                        .flex_1()
                        .min_w(px(0.))
                        .mr_2()
                        .opacity(move || if collapsed.get() { 0_f32 } else { 1. }),
                ),
        );
    }
    fox::layout_sider()
        .width(move || nav_width.get().clamp(168., 232.))
        .collapsed_width(COLLAPSED_WIDTH)
        .bordered()
        .scroll(fox::ScrollMode::None)
        .trigger(fox::SiderTrigger::Arrow)
        .collapsed(move || collapsed.get())
        .on_collapse(move |next| {
            fox::animate_spacing(if fox::borderless() {
                fox::Frame::Borderless
            } else {
                fox::Frame::Outlined
            });
            collapsed.set(next);
        })
        .content_style(|v| v.flex_1().pt_3())
        .child(
            view().child(tabs).child(
                fox::surface_motion(view())
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(4.))
                    .h(tab_height)
                    .translate_y(move || px(tab_height().0 * tab.get() as f32))
                    .bg(|| theme().primary)
                    .pointer_events(PointerEvents::None),
            ),
        )
        .child(fox::spacer())
        .child(when(
            move || {
                !collapsed.get()
                    && tab.get() != ABOUT_TAB
                    && app.updates.available.with(Option::is_some)
            },
            move || {
                view().mx_3().child(
                    fox::btn(app.text_fn("有可用更新"), move || {
                        status.set(Status::Idle);
                        app.show_updates();
                    })
                    .test_id("available-update"),
                )
            },
        ))
        .child(
            fox::surface_motion(fox::kicker(concat!("v", env!("CARGO_PKG_VERSION"))).m_3())
                .opacity(move || if collapsed.get() { 0_f32 } else { 1. }),
        )
}

pub(crate) fn settings(app: AppStore) -> View {
    let tab = app.settings_tab;
    let collapsed = signal(false);
    let editor = Editor::new(app);
    cleanup(move || {
        tab.try_set(0);
        app.recording.try_set(None);
        app.notice.try_set(String::new());
    });
    desktop::current_window().on_focus_change(move |focused| {
        if !focused {
            app.recording.set(None);
        }
    });
    let save = move || editor.save_message();
    on_key_with(
        "ctrl+s",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| save(),
    );
    let page = dynamic(move || {
        let i = tab.get();
        untracked(move || {
            let content = match i {
                0 => general::general(app),
                1 => models::models(editor),
                2 => agents::agents(editor),
                3 => ocr::ocr(editor),
                _ => about(app),
            };
            // A different section must not inherit the previous section's native scroll offset.
            view()
                .key(TABS[i].0)
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .child(
                    fox::layout_content()
                        .padded(false)
                        .scroll(fox::ScrollMode::Adaptive)
                        .child(
                            fox::container(fox::ContainerSize::Md).py_4().child(
                                fox::flex()
                                    .vertical()
                                    .nowrap()
                                    .size(fox::SpaceSize::Large)
                                    .child(fox::heading(app.text_fn(TABS[i].0)))
                                    .child(content),
                            ),
                        ),
                )
        })
    });
    let editable = move || (1..=3).contains(&tab.get());
    let status = editor.status;
    let message = move || match status.get() {
        Status::Idle => app.notice.get(),
        Status::Saved => app.text("已保存"),
        Status::Fetching => app.text("正在拉取模型…"),
        Status::Testing => app.text("已保存当前模型，正在测试连接…"),
        Status::Success(text) | Status::Error(text) => text,
    };
    let footer = when(
        move || editable() || !message().is_empty(),
        move || {
            fox::layout_footer()
                .bordered()
                .child(
                    view()
                        .h_full()
                        .flex_row()
                        .items_center()
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            fox::label(message)
                                .test_id("settings-status")
                                .select_text()
                                .flex_1()
                                .min_w(px(0.))
                                .number_of_lines(2)
                                .tooltip(fox::hint(message).max_w(px(360.)))
                                .text_color(move || match status.get() {
                                    Status::Saved | Status::Success(_) => role("success"),
                                    Status::Testing | Status::Fetching => role("body"),
                                    _ => theme().destructive,
                                }),
                        ),
                )
                .child(
                    view()
                        .h_full()
                        .flex_row()
                        .items_center()
                        .flex_shrink_0()
                        .child(when(editable, move || {
                            fox::primary(Icon::Save, app.text_fn("保存设置"), save)
                                .h(px(30.))
                                .test_id("save")
                        })),
                )
        },
    );
    paper()
        .test_id("settings-paper")
        .child(title_bar(
            app.text_fn("FoxGloss 设置"),
            app.text_fn("关闭"),
            move || app.settings.close(),
        ))
        .child(
            fox::layout()
                .has_sider()
                .child(navigation(app, tab, collapsed, status))
                .child(fox::layout().child(page).child(footer)),
        )
}

fn update_panel(app: AppStore) -> View {
    use crate::updates::Status;
    let updates = app.updates;
    let checking = move || updates.status.get() == Status::Checking;
    let available = move || updates.available.with(Option::is_some);
    let status = move || match updates.status.get() {
        Status::Checking => app.text("正在检查更新…"),
        Status::Failed => app.text("无法检查更新，请稍后重试。"),
        _ if available() => updates
            .available
            .with(|update| app.message("发现新版本 v{}", &[&update.as_ref().unwrap().version])),
        Status::Checked => app.text("已是最新版本"),
        Status::Idle => app.text("自动检查已关闭"),
    };
    fox::inset_group()
        .gap_2()
        .child(
            fox::toggle(
                app.text_fn("自动检查更新"),
                move || app.config.with(|c| c.auto_check_updates),
                move || {
                    let result = app.change(|c| c.auto_check_updates = !c.auto_check_updates);
                    app.notice.set(result.err().unwrap_or_default());
                },
            )
            .test_id("auto-check-updates"),
        )
        .child(
            fox::space()
                .size(fox::SpaceSize::Small)
                .child(
                    fox::btn(app.text_fn("检查更新"), move || {
                        app.notice.set(String::new());
                        app.check_updates(false);
                    })
                    .test_id("check-updates")
                    .disabled(checking),
                )
                .child(note(status).test_id("update-status").text_color(move || {
                    match updates.status.get() {
                        Status::Failed => theme().destructive,
                        Status::Checked if available() => role("success"),
                        _ => theme().muted_foreground,
                    }
                })),
        )
        .child(when(available, move || {
            fox::space()
                .size(fox::SpaceSize::Small)
                .child(when(
                    move || {
                        updates
                            .available
                            .with(|u| u.as_ref().is_some_and(|u| u.download.is_some()))
                    },
                    move || {
                        fox::primary(Icon::Download, app.text_fn("下载更新…"), move || {
                            app.open_update(true)
                        })
                        .test_id("download-update")
                    },
                ))
                .child(
                    fox::btn(app.text_fn("查看发布页…"), move || {
                        app.open_update(false)
                    })
                    .test_id("open-release"),
                )
        }))
}

fn about(app: AppStore) -> fox::Flex {
    let overview = fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Large)
        .child(
            fox::space()
                .nowrap()
                .size(fox::SpaceSize::Large)
                .child(fox::logo(112.))
                .child(
                    fox::flex()
                        .vertical()
                        .nowrap()
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            fox::space()
                                .size(fox::SpaceSize::Small)
                                .child(fox::label("FoxGloss").font_weight(FontWeight::SEMIBOLD))
                                .child(fox::sub(concat!("v", env!("CARGO_PKG_VERSION")))
                                    .font_family(fox::MONO)),
                        )
                        .child(fox::sub(app.text_fn(
                            "LGPL3-OC-1.0 在 LGPLv3 基础上增加了 Open Claude 条款，要求适用方披露模型信息。",
                        )))
                        .child(fox::sub(app.text_fn("许可页面")))
                        .child(
                            fox::sub(move || crate::i18n::license_url(app.language()))
                                .test_id("license-page-url")
                                .font_family(fox::MONO),
                        ),
                ),
        );
    let dependencies = fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Large)
        .child(
            fox::divider()
                .title(app.text_fn("组件与依赖许可"))
                .title_placement(fox::TitlePlacement::Left),
        )
        .child(fox::label("FoxUI-nsh  ·  LGPL-3.0-only"))
        .child(fox::sub(
            app.text_fn("IBM Plex Sans SC 与 Departure Mono  ·  SIL OFL 1.1"),
        ))
        .child(fox::sub("Google Material Icons Outlined  ·  Apache-2.0"))
        .child(fox::sub("PP-OCRv5 / OAR-OCR  ·  Apache-2.0"))
        .child(fox::sub("ONNX Runtime  ·  MIT"))
        .child(fox::sub("DirectML  ·  licenses/DirectML-LICENSE.txt"))
        .child(fox::sub(
            "unicode-ident  ·  (MIT OR Apache-2.0) AND Unicode-3.0",
        ))
        .child(fox::sub(app.text_fn(
            "ONNX Runtime 第三方声明随分发包附带（licenses/ThirdPartyNotices.txt）。",
        )));
    // One selection can cross the dependency rows, but never the disclosure buttons.
    let mut page = fox::flex()
        .vertical()
        .nowrap()
        .size(fox::SpaceSize::Large)
        .child(view().selectable(true).child(overview))
        .child(update_panel(app))
        .child(view().selectable(true).child(dependencies))
        .child(fox::divider().dashed());
    for (label, body) in [
        ("FoxGloss 许可全文", include_str!("../../../../../LICENSE")),
        (
            "FoxUI-nsh 许可全文",
            include_str!("../../../../../../FoxUI-nsh/LICENSE"),
        ),
        ("字体声明", fox::FONT_NOTICES),
        (
            "图标声明",
            include_str!("../../../../../../FoxUI-nsh/icons/LICENSE"),
        ),
        (
            "PP-OCRv5 / OAR-OCR 许可全文",
            include_str!("../../../../../licenses/PP-OCRv5-OAR-OCR-Apache-2.0.txt"),
        ),
        (
            "ONNX Runtime 许可全文",
            include_str!("../../../../../licenses/ONNX-Runtime-LICENSE.txt"),
        ),
        (
            "Unicode 许可声明",
            include_str!("../../../../../licenses/Unicode-3.0.txt"),
        ),
    ] {
        let open = signal(false);
        page = page
            .child(
                fox::action(move || open.update(|v| *v = !*v))
                    .justify_start()
                    .child(fox::chevron(move || open.get(), 14.))
                    .child(fox::label(app.text_fn(label))),
            )
            .child(when(open, move || {
                view().selectable(true).child(note(body))
            }));
    }
    page
}

mod agents;
mod general;
mod models;
mod ocr;
mod profiles;

use super::*;
use crate::platform::ACTIONS;
use foxgloss_core::config::*;
use nsh_core::element::desktop;
use profiles::{Draft, Editor};
use serde_json::{Value, json};

const TABS: [(&str, Icon); 5] = [
    ("常规与快捷键", Icon::Settings),
    ("模型与传输", Icon::CloudUpload),
    ("翻译 Agent", Icon::Sparkles),
    ("OCR 引擎", Icon::Image),
    ("关于与许可", Icon::InformationCircle),
];

fn navigation(tab: Signal<usize>) -> View {
    let mut tabs = nsh_base::tabs()
        .orientation(Some(Axis::Vertical))
        .accessibility_label("设置分组");
    for (i, (label, icon)) in TABS.into_iter().enumerate() {
        let active = move || tab.get() == i;
        tabs = tabs.child(
            fox::control_motion(nsh_base::tab())
                .test_id(&format!("tab-{i}"))
                .accessibility_label(label)
                .selected(active)
                .on_press(move || tab.set(i))
                .flex_row()
                .gap_2()
                .items_center()
                .px_3()
                .h(px(40.))
                .bg(move || {
                    if active() {
                        role("inset")
                    } else {
                        role("subtle")
                    }
                })
                .text_color(move || if active() { role("ink") } else { role("body") })
                .hover(|s| s.bg(|| role("plain-hover")))
                .active(|s| s.bg(|| role("press-tint")))
                .focus_visible(|s| s.inset_ring(px(2.)).inset_ring_color(|| theme().ring))
                .child(fox::icon(icon, 17.))
                .child(fox::label(label)),
        );
    }
    fox::surface_motion(view())
        .w(px(168.))
        .flex_shrink_0()
        .bg(|| role("subtle"))
        .pt_3()
        .border_r(fox::hairline)
        .border_color(|| role("divider"))
        .child(
            view().child(tabs).child(
                fox::surface_motion(view())
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(4.))
                    .h(px(40.))
                    .translate_y(move || px(40. * tab.get() as f32))
                    .bg(|| theme().primary)
                    .pointer_events(PointerEvents::None),
            ),
        )
        .child(view().flex_1())
        .child(fox::kicker(concat!("v", env!("CARGO_PKG_VERSION"))).m_3())
}

pub(crate) fn settings(app: AppStore) -> View {
    let tab = signal(0usize);
    let editor = Editor::new(app);
    cleanup(move || {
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
                _ => about(),
            };
            scroller(
                "设置滚动条",
                fox::column()
                    .gap_3()
                    .pl_4()
                    .pr_1()
                    .py_4()
                    .child(fox::heading(TABS[i].0))
                    .child(content),
            )
        })
    });
    paper()
        .test_id("settings-paper")
        .child(
            header()
                .pl_3()
                .child(fox::label("FoxGloss 设置").font_weight(FontWeight::SEMIBOLD))
                .child(view().flex_1())
                .child(close(app.settings)),
        )
        .child(
            view()
                .flex_row()
                .flex_1()
                .min_h(px(0.))
                .child(navigation(tab))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .child(page)
                        .child(fox::line())
                        .child(
                            fox::row()
                                .p_2()
                                .child(
                                    fox::sub(move || app.notice.get())
                                        .flex_1()
                                        .number_of_lines(3)
                                        .text_color(move || {
                                            if app.notice.get() == "已保存" {
                                                role("success")
                                            } else {
                                                theme().destructive
                                            }
                                        }),
                                )
                                .child(when(
                                    move || (1..=3).contains(&tab.get()),
                                    move || {
                                        fox::primary(Icon::Save, "保存设置", save)
                                            .h(px(32.))
                                            .test_id("save")
                                    },
                                )),
                        ),
                ),
        )
}

fn about() -> View {
    let mut page = fox::column()
        .gap_3()
        .child(fox::label(concat!("FoxGloss  ", env!("CARGO_PKG_VERSION"))))
        .child(fox::sub(
            "LGPL3-OC-1.0 在 LGPLv3 上加入 Open Claude 条款，对适用方规定模型披露要求。",
        ))
        .child(fox::line())
        .child(fox::label("FoxUI-nsh  ·  LGPL-3.0-only"))
        .child(fox::sub(
            "IBM Plex Sans SC 与 Departure Mono  ·  SIL OFL 1.1",
        ))
        .child(fox::sub("Ionicons  ·  MIT"));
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
    ] {
        let open = signal(false);
        page = page
            .child(
                fox::action(move || open.update(|v| *v = !*v))
                    .justify_start()
                    .child(fox::chevron(move || open.get(), 14.))
                    .child(fox::label(label)),
            )
            .child(when(open, move || fox::sub(body).selectable(true)));
    }
    page
}

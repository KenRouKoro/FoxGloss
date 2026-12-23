mod selector;
mod settings;
mod translate;
pub(crate) use selector::selector;
pub(crate) use settings::{ABOUT_TAB, settings};
pub(crate) use translate::{quick, screenshot};

use super::{AppStore, Surface, Translation, translation::Stage};
use foxui_nsh::{self as fox, Icon, role, theme};
use nsh_core::prelude::*;

// Reserve the same space across selections, including the longest translated language name.
fn language_width(app: AppStore) -> f32 {
    let font = format!("{}px \"{}\"", 13. * font_scale(), fox::SANS);
    let widest = crate::i18n::LANGUAGES
        .iter()
        .map(|(_, label)| {
            let name = app.text(label);
            // The first surface can be measured with the Windows fallback face
            // while the bundled font is still loading.
            measure_text(&font, &name).0 + 0.65 * name.chars().count() as f32 * font_scale()
        })
        .fold(0.0_f32, f32::max);
    (widest.ceil() + 50.).max(106.)
}

pub(super) fn paper() -> View {
    fox::surface_motion(view())
        .flex_1()
        .min_w(px(0.))
        .min_h(px(0.))
        .bg(|| theme().card)
        .text_color(|| role("ink"))
        .font_family(fox::SANS)
        .border(fox::frame_width)
        .border_color(|| role("line"))
}

fn header(content: impl IntoElement) -> View {
    view()
        .window_drag(true)
        .flex_shrink_0()
        .child(fox::layout_header().bordered().child(content))
}

pub(super) fn title_bar(
    title: impl IntoReactive<SharedString>,
    close_label: impl IntoReactive<SharedString>,
    on_close: impl Fn() + 'static,
) -> View {
    header(
        fox::space()
            .nowrap()
            .flex_1()
            .child(fox::logo(32.))
            .child(fox::label(title).font_weight(FontWeight::SEMIBOLD))
            .child(fox::spacer())
            .child(tool(Icon::Close, close_label, on_close)),
    )
}

fn tool(
    icon: Icon,
    name: impl IntoReactive<SharedString>,
    f: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    fox::tool(icon, name, f).size(px(28.))
}

fn close(surface: Surface, name: impl IntoReactive<SharedString>) -> nsh_base::ButtonElement {
    tool(Icon::Close, name, move || surface.close())
}

fn glyph(a: Icon, b: Icon, active: impl Fn() -> bool + Copy + 'static) -> View {
    let layer = move |icon, show| {
        fox::control_motion(view())
            .absolute()
            .inset_0()
            .opacity(move || if active() == show { 1_f32 } else { 0. })
            .child(fox::icon(icon, 16.))
    };
    view()
        .size(px(16.))
        .pointer_events(PointerEvents::None)
        .child(layer(a, false))
        .child(layer(b, true))
}

fn primary(
    label: impl Fn() -> String + Copy + 'static,
    compact: impl Fn() -> bool + Copy + 'static,
    icon: impl IntoElement,
    f: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    fox::action(f)
        .bg(|| theme().primary)
        .text_color(|| theme().primary_foreground)
        .hover(|s| {
            s.bg(|| role("hover"))
                .text_color(|| theme().primary_foreground)
        })
        .active(|s| s.bg(|| role("pressed")).scale(0.955))
        .accessibility_label(move || Some(SharedString::from(label())))
        .tooltip(fox::hint(label))
        .child(icon)
        .child(when(
            move || !compact(),
            move || {
                fox::label(label)
                    .font_weight(FontWeight::SEMIBOLD)
                    .number_of_lines(1)
            },
        ))
}

fn error(app: AppStore, p: Translation) -> impl IntoElement {
    when(
        move || p.error.with(Option::is_some),
        move || {
            fox::label(move || {
                p.error.with(|e| {
                    e.as_ref()
                        .map(|e| e.localized(app.language()))
                        .unwrap_or_default()
                })
            })
            .text_color(|| theme().destructive)
            .select_text()
        },
    )
}

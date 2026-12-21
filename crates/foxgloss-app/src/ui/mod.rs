mod selector;
mod settings;
mod translate;
pub(crate) use selector::selector;
pub(crate) use settings::settings;
pub(crate) use translate::{quick, screenshot};

use super::{AppStore, Surface, Translation, translation::Stage};
use foxui_nsh::{self as fox, Icon, role, theme};
use nsh_core::{geometry::Axis, prelude::*};

fn paper() -> View {
    fox::surface_motion(view())
        .flex_1()
        .bg(|| theme().card)
        .text_color(|| role("ink"))
        .font_family(fox::SANS)
        .border(fox::frame_width)
        .border_color(|| role("line"))
}

fn header() -> View {
    fox::surface_motion(fox::row())
        .gap(px(4.))
        .window_drag(true)
        .h(px(36.))
        .flex_shrink_0()
        .px(px(4.))
        .bg(|| role("header"))
        .border_b(fox::hairline)
        .border_color(|| role("divider"))
}

fn tool(icon: Icon, name: &'static str, f: impl Fn() + 'static) -> nsh_base::ButtonElement {
    fox::tool(icon, name, f).size(px(28.))
}

fn close(surface: Surface) -> nsh_base::ButtonElement {
    tool(Icon::Close, "关闭", move || surface.close())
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
    label: impl IntoReactive<SharedString>,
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
        .child(icon)
        .child(
            fox::label(label)
                .font_weight(FontWeight::SEMIBOLD)
                .number_of_lines(1),
        )
}

fn error(message: Signal<String>) -> impl IntoElement {
    when(
        move || !message.get().is_empty(),
        move || {
            fox::label(move || message.get())
                .text_color(|| theme().destructive)
                .selectable(true)
        },
    )
}

fn scroller(label: &'static str, content: impl IntoElement) -> View {
    fox::adaptive_scroll(
        scroll().child(view().pr(px(12.)).child(content)),
        Axis::Vertical,
        label,
    )
    .flex_1()
}

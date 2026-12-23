use super::*;
use foxgloss_capture::PixelRect;
use nsh_core::{TouchEvent, TouchPhase, element::ImageSrc};

struct Pixels(std::sync::Arc<foxgloss_core::geometry::CaptureRegion>);
impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        &self.0.image_rgba
    }
}

pub(crate) fn selector(app: AppStore) -> View {
    let image_data = app.frozen.get().expect("截图尚未完成");
    let (x, y) = image_data.screen_origin_px;
    let (width, height) = (image_data.width, image_data.height);
    let s = image_data.scale_factor;
    let pixels = ImageSrc::rgba(width, height, Pixels(image_data));
    let start = signal(None::<(i32, i32)>);
    let end = signal((x, y));
    let rect = move || {
        let (a, b) = end.get();
        let (u, v) = start.get().unwrap_or((a, b));
        PixelRect::new(u.min(a), v.min(b), u.abs_diff(a), v.abs_diff(b))
    };
    let locate = move |pos: Point<Points>| {
        (
            x + (pos.x.0 * s).round().clamp(0., width as f32) as i32,
            y + (pos.y.0 * s).round().clamp(0., height as f32) as i32,
        )
    };
    cleanup(move || {
        app.frozen.try_with(|v| *v = None);
    });
    // 外框叠在冻结画面上，保留屏幕边缘的选区坐标和命中范围。
    let frame = view()
        .test_id("capture-frame")
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .border(px(3.))
        .border_color(|| theme().primary)
        .child(
            view()
                .flex_1()
                .border_1()
                .border_color(|| theme().primary_foreground),
        );
    let outline = view()
        .absolute()
        .pointer_events(PointerEvents::None)
        .style_when(move || start.get().is_none(), |s| s.hidden())
        .left(move || px((rect().x - x) as f32 / s))
        .top(move || px((rect().y - y) as f32 / s))
        .w(move || px(rect().width as f32 / s))
        .h(move || px(rect().height as f32 / s))
        .border(px(2.))
        .border_color(|| theme().primary)
        .bg(|| role("accent").opacity(0.14));
    let hud = view()
        .absolute()
        .pointer_events(PointerEvents::None)
        .bg(|| role("tag"))
        .px_2()
        .py_1()
        .left(move || {
            px(((end.get().0 - x) as f32 / s + 12.).min((width as f32 / s - 300.).max(0.)))
        })
        .top(
            move || px(((end.get().1 - y) as f32 / s + 16.).min((height as f32 / s - 32.).max(0.))),
        )
        .child(
            text(move || {
                let r = rect();
                if start.get().is_some() {
                    format!("X {}  Y {}   {} × {} px", r.x, r.y, r.width, r.height)
                } else {
                    format!("X {}  Y {}   {}", r.x, r.y, app.text("拖动框选，右键取消"))
                }
            })
            .test_id("selection-hud")
            .font_family(fox::MONO)
            .text_size(px(12.))
            .text_color(|| role("tag-ink")),
        );
    view()
        .flex_1()
        .test_id("capture-area")
        .cursor(Cursor::Crosshair)
        .child(
            image(pixels)
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(ResizeMode::Stretch)
                .fade_duration(0.)
                .pointer_events(PointerEvents::None),
        )
        .child(frame)
        .child(outline)
        .child(hud)
        .on_context_menu(move |_: &ContextMenuEvent| app.selector.close())
        .on_mouse_move(move |e: &MouseEvent| end.set(locate(e.position)))
        .on_touch(move |event: &TouchEvent| {
            let Some(p) = event.points.iter().find(|p| p.changed) else {
                return;
            };
            let here = locate(p.location);
            end.set(here);
            match event.phase {
                TouchPhase::Start => start.set(Some(here)),
                TouchPhase::End => {
                    let selection = rect();
                    start.set(None);
                    if selection.width != 0 && selection.height != 0 {
                        app.select(selection);
                    }
                }
                TouchPhase::Cancel => start.set(None),
                TouchPhase::Move => {}
            }
        })
}

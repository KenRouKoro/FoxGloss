use std::time::Duration;

use foxgloss_capture::{MonitorInfo, PixelRect};
use foxgloss_core::{
    auto_dismiss::{AutoDismissController, DismissAction, FocusTarget},
    config::WindowKind,
};
use foxgloss_llm::CancellationToken;
use nsh_core::{
    desktop::{WindowAttributes, WindowFrame, WindowFrameStyle, WindowLevel, WindowPosition},
    element::{
        Stored,
        desktop::{self, WindowRef},
    },
    geometry::{point, size},
    prelude::*,
    time::{Instant, now},
};

pub(crate) const QUICK_SIZE: Size<Points> = size(px(420.), px(280.));
pub(crate) const QUICK_MIN_SIZE: Size<Points> = size(px(392.), px(235.));

#[derive(Clone, Copy)]
pub(crate) struct Surface {
    pub kind: WindowKind,
    pub open: Signal<bool>,
    pub pinned: Signal<bool>,
    pub task: Stored<CancellationToken>,
    window: Stored<Option<WindowRef>>,
    bounds: Stored<WindowFrame>,
    dismiss: Stored<AutoDismissController>,
    start: Stored<Instant>,
    popups: Stored<usize>,
    edit_menu: Stored<bool>,
}

impl Surface {
    const MAX_AUTO_HEIGHT_RATIO: f32 = 2.0 / 3.0;

    pub fn new(kind: WindowKind) -> Self {
        Self {
            kind,
            open: signal(false),
            pinned: signal(false),
            task: stored(CancellationToken::new()),
            window: stored(None),
            bounds: stored(WindowFrame::default()),
            dismiss: stored(AutoDismissController::new(kind)),
            start: stored(now()),
            popups: stored(0),
            edit_menu: stored(false),
        }
    }

    pub fn begin(self) -> CancellationToken {
        let token = CancellationToken::new();
        self.task.replace(token.clone()).cancel();
        token
    }

    pub fn current_size(self) -> Option<Size<Points>> {
        self.window
            .with(|w| w.as_ref().and_then(WindowRef::state))
            .map(|state| state.bounds.size)
    }

    pub fn show(self, bounds: WindowFrame) {
        if let Some(win) = self.window.get() {
            if !self.pinned.get_untracked() && self.kind != WindowKind::Settings {
                // Reusing an open translation window only changes its anchor.
                win.set_bounds(match self.kind {
                    WindowKind::QuickTranslate | WindowKind::ScreenshotTranslate => WindowFrame {
                        width: None,
                        height: None,
                        ..bounds
                    },
                    _ => bounds,
                });
            }
            win.focus();
            return;
        }
        self.bounds.replace(bounds);
        self.open.set(true);
    }

    fn now(self) -> u64 {
        now().duration_since(self.start.get()).as_millis() as u64
    }

    fn target(self) -> FocusTarget {
        if self
            .window
            .with(|w| w.as_ref().and_then(WindowRef::state))
            .is_some_and(|s| !s.focused)
        {
            FocusTarget::External
        } else {
            FocusTarget::Window
        }
    }

    fn apply(self, action: DismissAction) {
        if action == DismissAction::CloseAndCancel {
            self.task.get().cancel();
            self.open.set(false);
            self.window.replace(None);
            self.pinned.set(false);
            self.popups.replace(0);
            self.edit_menu.replace(false);
        }
    }

    pub fn close(self) {
        self.apply(self.dismiss.with(|d| d.close()));
    }

    pub fn pin(self) {
        let pinned = !self.pinned.get_untracked();
        self.dismiss.with(|d| d.set_pinned(self.now(), pinned));
        self.pinned.set(pinned);
    }

    /// Fit content until the user resizes this instance. These values live with the
    /// mounted window, so closing and reopening starts a new automatic layout.
    pub fn fit_height(
        self,
        viewport: Signal<Size<Points>>,
        preferred_height: impl Fn() -> Option<f32> + 'static,
    ) {
        let Some(win) = self.window.get() else {
            return;
        };
        let previous = stored(None::<Size<Points>>);
        let pending = stored(None::<Points>);
        let manual = stored(false);
        effect(move || {
            if manual.get() {
                return;
            }
            let Some(state) = win.state() else { return };
            let live = viewport.get();
            let settled = state.content_bounds.size;
            let changed = |a: Points, b: Points| (a.0 - b.0).abs() > 1.;
            // NSH updates the viewport during a drag and reports window bounds after
            // release. Never send a competing resize while the two disagree.
            if state.minimized
                || changed(live.width, settled.width)
                || changed(live.height, settled.height)
            {
                return;
            }
            if let Some(old) = previous.replace(Some(settled))
                && (changed(old.width, settled.width)
                    || (changed(old.height, settled.height)
                        && pending.get().is_none_or(|h| changed(h, settled.height))))
            {
                manual.replace(true);
                return;
            }
            // Keep at most one resize in flight, even during a stream of text updates.
            if let Some(target) = pending.get() {
                if changed(target, settled.height) {
                    return;
                }
                pending.replace(None);
            }
            let Some(preferred) = preferred_height() else {
                return;
            };
            let displays = desktop::displays();
            let work_area = displays
                .iter()
                .find(|d| Some(d.id) == state.display)
                .or_else(|| displays.iter().find(|d| d.primary))
                .map(|d| d.visible_bounds);
            let limit = work_area
                .map(|area| area.size.height.0 * Self::MAX_AUTO_HEIGHT_RATIO)
                .unwrap_or(preferred);
            let height = px(preferred.min(limit).max(1.));
            if changed(settled.height, height) {
                // A popup anchored near the bottom may need to grow upward.
                let y = work_area
                    .map(|area| area.bottom() - height)
                    .filter(|y| height > settled.height && *y < state.bounds.origin.y);
                pending.replace(Some(height));
                win.set_bounds(WindowFrame {
                    y,
                    height: Some(height),
                    animated: Some(false),
                    ..WindowFrame::default()
                });
            }
        });
    }

    pub fn popup(self, opened: bool) {
        if opened {
            self.popups.with(|n| *n += 1);
            self.dismiss.with(|d| d.popup_opened());
        } else if self.popups.get() > 0 {
            self.popups.with(|n| *n -= 1);
            let target = self.target();
            self.apply(
                self.dismiss
                    .with(|d| d.popup_closed(self.now(), target))
                    .expect("浮层数与窗口记录不符"),
            );
        }
    }

    pub fn editing(self, open: bool) {
        if self.edit_menu.replace(open) != open {
            self.popup(open);
        }
    }

    fn focus(self, target: FocusTarget) {
        self.apply(self.dismiss.with(|d| d.update_focus(self.now(), target)));
        // 两种菜单均画在当前 NSH 窗口内。前台切到其他窗口时，菜单一起收起。
        if target == FocusTarget::External {
            self.editing(false);
            while self.popups.get() > 0 {
                self.popup(false);
            }
        }
    }

    fn bind(self) {
        let win = desktop::current_window();
        self.window.replace(Some(win.clone()));
        self.dismiss.with(|d| d.show(self.now()));
        if self.kind.policy().auto_close_on_blur {
            win.focus();
            win.on_focus_change(move |focused| {
                self.focus(if focused {
                    FocusTarget::Window
                } else {
                    FocusTarget::External
                })
            });
            set_timeout(
                Duration::from_millis(self.kind.policy().blur_grace_ms),
                move || self.focus(self.target()),
            );
            on_key_with(
                "escape",
                KeyOptions {
                    when: nsh_core::keymap::When::Always,
                    ..Default::default()
                },
                move |_| {
                    self.apply(self.dismiss.with(|d| d.escape()));
                },
            );
        }
        // NSH 在打开时把窗口限制在工作区，选区需要连任务栏一起覆盖。
        if self.kind == WindowKind::ScreenshotSelector {
            win.set_bounds(self.bounds.get());
        }
    }

    pub fn render(
        self,
        id: &'static str,
        title: impl Fn() -> String + Copy + 'static,
        content: impl Fn() -> View + Copy + 'static,
    ) -> impl IntoElement {
        when(self.open, move || {
            let screen = self.kind == WindowKind::ScreenshotSelector;
            let settings = self.kind == WindowKind::Settings;
            let mut attr = WindowAttributes::default();
            attr.frame = Some(WindowFrameStyle::None);
            attr.maximizable = Some(self.kind.policy().allow_maximize);
            attr.minimizable = Some(false);
            attr.resizable = Some(!screen);
            attr.movable = Some(!screen);
            attr.taskbar = Some(settings);
            attr.shadow = Some(false);
            attr.close_on_escape = Some(false);
            attr.close_on_blur = Some(false);
            attr.level = Some(if settings {
                WindowLevel::Normal
            } else if screen {
                WindowLevel::AboveDock
            } else {
                WindowLevel::Floating
            });
            let frame = self.bounds.get();
            let mut position = WindowPosition::Center;
            if let (Some(x), Some(y)) = (frame.x, frame.y) {
                position = WindowPosition::At(point(x, y));
            }
            let mut window = desktop::window().id(id).title(title);
            let (width, height, min) = match self.kind {
                WindowKind::QuickTranslate => (
                    QUICK_SIZE.width.0,
                    QUICK_SIZE.height.0,
                    Some(QUICK_MIN_SIZE),
                ),
                WindowKind::Settings => {
                    if let Some(d) = desktop::displays().iter().find(|d| d.primary) {
                        window = window.display(d.id);
                        let s = d.visible_bounds.size;
                        attr.max_size = Some(Some(size(
                            px((s.width.0 * 0.8).max(680.)),
                            px((s.height.0 * 0.8).max(480.)),
                        )));
                    }
                    (760., 560., Some(size(px(680.), px(480.))))
                }
                WindowKind::ScreenshotSelector => (0., 0., None),
                _ => (540., 380., Some(size(px(510.), px(312.)))),
            };
            attr.min_size = Some(min);
            window
                .default_size(size(
                    frame.width.unwrap_or(px(width)),
                    frame.height.unwrap_or(px(height)),
                ))
                .default_position(position)
                .attributes(attr)
                .on_open_change(move |_| self.close())
                .content(move || {
                    self.bind();
                    let edit = foxui_nsh::edit_menu_host();
                    content().child(edit)
                })
        })
    }
}

pub(crate) fn frame(
    rect: PixelRect,
    monitor: MonitorInfo,
    monitors: &[MonitorInfo],
) -> WindowFrame {
    let scale = monitor.scale_factor;
    let bounds = monitor.bounds;
    // NSH 先排主屏，其余按物理左上角排序。
    let displays = desktop::displays();
    let mut ordered = monitors.to_vec();
    ordered.sort_by_key(|m| (!m.is_primary, m.bounds.x, m.bounds.y));
    let origin = ordered
        .iter()
        .position(|m| m.id == monitor.id)
        .and_then(|i| displays.get(i))
        .map(|d| d.bounds.origin)
        .unwrap_or_else(|| point(px(bounds.x as f32 / scale), px(bounds.y as f32 / scale)));
    WindowFrame {
        x: Some(origin.x + px((rect.x - bounds.x) as f32 / scale)),
        y: Some(origin.y + px((rect.y - bounds.y) as f32 / scale)),
        width: Some(px(rect.width as f32 / scale)),
        height: Some(px(rect.height as f32 / scale)),
        animated: Some(false),
    }
}

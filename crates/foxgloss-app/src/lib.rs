mod platform;
pub mod services;
mod translation;
mod ui;
mod windows;

use foxgloss_capture::{
    MonitorInfo, PixelRect, anchor_popup_near_rect, crop_region, popup_near_cursor,
};
use foxgloss_core::{config::*, geometry::CaptureRegion};
use foxui_nsh as fox;
use nsh_core::{element::desktop, prelude::*};
use services::{Desktop, Engines, Services};
use std::{collections::BTreeMap, sync::Arc};
use translation::Translation;
use windows::{Surface, frame};

#[native_module("foxgloss/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    match platform::startup().and_then(|(config, services)| mount(config, services)) {
        Ok(view) => view,
        Err(error) => {
            log::error!("{error}");
            fox::install(false);
            view().child(
                desktop::window()
                    .id("startup")
                    .title("FoxGloss")
                    .attributes({
                        let mut a = nsh_core::desktop::WindowAttributes::default();
                        a.maximizable = Some(false);
                        a.minimizable = Some(false);
                        a.frame = Some(nsh_core::desktop::WindowFrameStyle::None);
                        a.shadow = Some(false);
                        a
                    })
                    .on_open_change(|_| desktop::quit())
                    .content(move || {
                        let edit = fox::edit_menu_host();
                        fox::group()
                            .flex_1()
                            .child(edit)
                            .child(
                                view()
                                    .window_drag(true)
                                    .h(px(36.))
                                    .child(fox::heading("启动失败")),
                            )
                            .child(fox::label(error.clone()))
                            .child(fox::btn("退出", desktop::quit))
                    }),
            )
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AppStore {
    owner: Owner,
    services: Stored<Services>,
    engines: Stored<Engines>,
    config: Signal<AppConfig>,
    quick: Translation,
    photo: Translation,
    selector: Surface,
    settings: Surface,
    frozen: Stored<Option<Arc<CaptureRegion>>>,
    monitors: Stored<Vec<MonitorInfo>>,
    overlay: Stored<bool>,
    notice: Signal<String>,
    hotkey_errors: Signal<BTreeMap<ActionId, String>>,
    recording: Signal<Option<ActionId>>,
}

pub fn mount(config: AppConfig, services: Services) -> Result<View, String> {
    desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
    let engines =
        (services.engines)(&config, services.secrets.clone()).map_err(|e| e.to_string())?;
    services
        .desktop
        .configure_clipboard(config.clipboard_watch.clone())
        .map_err(|e| e.to_string())?;
    let theme = &config.theme;
    fox::install_with_palette(
        match theme.appearance {
            ThemeAppearance::System => dark(),
            ThemeAppearance::Dark => true,
            ThemeAppearance::Light => false,
        },
        match theme.frame {
            ThemeFrame::Outlined => fox::Frame::Outlined,
            ThemeFrame::Borderless => fox::Frame::Borderless,
        },
        match theme.palette {
            ThemePalette::Glacier => fox::Palette::Glacier,
            ThemePalette::Koro => fox::Palette::Koro,
        },
    );
    if theme.appearance == ThemeAppearance::System {
        set_color_scheme(Appearance::System);
    }
    let app = AppStore {
        owner: Owner::current(),
        config: signal(config),
        services: stored(services),
        engines: stored(engines),
        quick: Translation::new(WindowKind::QuickTranslate),
        photo: Translation::new(WindowKind::ScreenshotTranslate),
        selector: Surface::new(WindowKind::ScreenshotSelector),
        settings: Surface::new(WindowKind::Settings),
        frozen: stored(None),
        monitors: stored(Vec::new()),
        overlay: stored(false),
        notice: signal(String::new()),
        hotkey_errors: signal(BTreeMap::new()),
        recording: signal(None),
    };
    platform::listen(app)?;
    cleanup(move || {
        for surface in [
            app.quick.surface,
            app.photo.surface,
            app.selector,
            app.settings,
        ] {
            surface.task.try_with(|task| task.cancel());
        }
    });
    Ok(view()
        .child(
            app.settings
                .render("settings", "FoxGloss 设置", move || ui::settings(app)),
        )
        .child(
            app.quick
                .surface
                .render("quick_translate", "快译", move || ui::quick(app)),
        )
        .child(
            app.selector
                .render("screenshot_selector", "截图选区", move || {
                    ui::selector(app)
                }),
        )
        .child(
            app.photo
                .surface
                .render("screenshot_translate", "提字翻译", move || {
                    ui::screenshot(app)
                }),
        ))
}

impl AppStore {
    fn runtime(self) -> tokio::runtime::Handle {
        self.services.with(|s| s.runtime.handle().clone())
    }
    fn desktop(self) -> Arc<dyn Desktop> {
        self.services.with(|s| s.desktop.clone())
    }
    fn settings(self) {
        self.settings.show(Default::default());
    }

    fn report(self, message: impl ToString) {
        self.notice.set(message.to_string());
        self.settings();
    }

    fn save(self, config: AppConfig) -> Result<(), String> {
        config.validate().map_err(|e| e.to_string())?;
        let before = self.config.get_untracked();
        let rebuild = before.agent_profiles != config.agent_profiles
            || before.model_profiles != config.model_profiles
            || before.ocr != config.ocr;
        self.services.with(|s| {
            let engines = if rebuild {
                Some((s.engines)(&config, s.secrets.clone()).map_err(|e| e.to_string())?)
            } else {
                None
            };
            let watch = before.clipboard_watch != config.clipboard_watch;
            if watch {
                s.desktop
                    .configure_clipboard(config.clipboard_watch.clone())
                    .map_err(|e| e.to_string())?;
            }
            if let Err(e) = config.save(&s.config_path) {
                if watch {
                    s.desktop
                        .configure_clipboard(before.clipboard_watch)
                        .map_err(|undo| format!("{e}，还原失败，{undo}"))?;
                }
                return Err(e.to_string());
            }
            if let Some(engines) = engines {
                self.engines.replace(engines);
            }
            Ok(())
        })?;
        self.config.set(config);
        Ok(())
    }

    fn change(self, edit: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
        let mut next = self.config.get_untracked();
        edit(&mut next);
        self.save(next)
    }

    fn quick_input(self, source: String, edit: bool) -> Result<(), foxgloss_capture::CaptureError> {
        let desktop = self.desktop();
        let cursor = desktop.cursor_position()?;
        let monitors = desktop.monitors()?;
        let monitor = *monitors
            .iter()
            .find(|m| m.bounds.contains(cursor))
            .ok_or(foxgloss_capture::CaptureError::NoMonitors)?;
        let s = monitor.scale_factor;
        let rect = popup_near_cursor(
            cursor,
            ((420. * s) as u32, (280. * s) as u32),
            ((14. * s) as u32, (18. * s) as u32),
            monitor.work_area,
        );
        self.quick
            .prepare(&self.config.get_untracked(), source, edit);
        self.quick.surface.show(frame(rect, monitor, &monitors));
        if !edit {
            self.quick.translate(self);
        }
        Ok(())
    }

    fn select(self, rect: PixelRect) {
        let monitors = self.monitors.get();
        let image = self.frozen.get().expect("选区需要冻结截图");
        let crop = match crop_region(&image, rect, &monitors) {
            Ok(crop) => crop,
            Err(e) => {
                self.selector.close();
                self.report(e);
                return;
            }
        };
        self.selector.close();
        let monitor = *monitors
            .iter()
            .find(|m| m.bounds.contains(image.screen_origin_px))
            .expect("冻结画面所属显示器");
        let s = monitor.scale_factor;
        let popup = anchor_popup_near_rect(
            rect,
            ((540. * s) as u32, (380. * s) as u32),
            (10. * s) as u32,
            monitor.work_area,
        );
        let panel = self.photo;
        panel.prepare(&self.config.get_untracked(), String::new(), false);
        panel.overlay.set(self.overlay.get());
        panel.capture.replace(Some(Arc::new(crop)));
        panel.surface.show(frame(popup, monitor, &monitors));
        panel.recognize(self, None);
    }
}

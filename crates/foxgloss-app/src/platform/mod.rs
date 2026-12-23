use super::*;
use foxgloss_capture::{CaptureError, CaptureTarget, ClipboardEvent, SelectionOutcome};
use foxgloss_core::overlay::ScreenshotTranslateMode;
use nsh_core::element::{
    ImageSrc,
    desktop::{MenuItem, set_tray, tray},
};
use std::{sync::mpsc::TryRecvError, time::Duration};

#[cfg(windows)]
pub(crate) fn startup() -> Result<(AppConfig, Services), String> {
    use foxgloss_capture::{WindowsBackend, WindowsHotkeys};
    let path = AppConfig::config_path().map_err(|e| e.localized(UiLanguage::System))?;
    let config = match AppConfig::load(&path) {
        Ok(c) => c,
        Err(ConfigError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => AppConfig::default(),
        Err(e) => return Err(e.localized(UiLanguage::System)),
    };
    let language = config.ui_language;
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    Ok((
        config,
        Services {
            desktop: Arc::new(WindowsBackend::default()),
            hotkeys: Box::new(WindowsHotkeys::new().map_err(|e| e.localized(language))?),
            secrets: Arc::new(foxgloss_core::secrets::KeyringSecretStore),
            engines: Box::new(Engines::new),
            releases: Arc::new(crate::updates::GitHub),
            config_path: path,
            runtime,
        },
    ))
}

#[cfg(not(windows))]
pub(crate) fn startup() -> Result<(AppConfig, Services), String> {
    Err(i18n::get(UiLanguage::System, "桌面采集需要 Windows 10 或更高版本").into())
}

pub(crate) const ACTIONS: [(ActionId, &str); 6] = {
    use ActionId::*;
    [
        (QuickInputTranslate, "快译"),
        (ScreenshotTextTranslate, "截图翻译"),
        (SelectionCopyTranslate, "划词翻译"),
        (ScreenshotOverlayTranslate, "原图覆写"),
        (OpenSettings, "设置"),
        (ToggleClipboardWatch, "剪贴板监听"),
    ]
};

#[derive(Clone, PartialEq)]
pub(super) enum ShortcutIssue {
    Occupied(HotkeySpec),
    Conflict(HotkeySpec),
    Invalid(HotkeyError),
    Registration(CaptureError),
}

impl ShortcutIssue {
    pub(super) fn text(&self, app: AppStore) -> String {
        match self {
            Self::Occupied(key) => app.message("{} 已被其他程序占用", &[key]),
            Self::Conflict(key) => app.message("{} 已重复绑定", &[key]),
            Self::Invalid(e) => app.describe(e),
            Self::Registration(e) => app.describe(e),
        }
    }
}

impl AppStore {
    pub(crate) fn dispatch(self, action: ActionId) {
        use ActionId::*;
        match action {
            OpenSettings => self.settings(),
            ToggleClipboardWatch => {
                if let Err(e) =
                    self.change(|c| c.clipboard_watch.enabled = !c.clipboard_watch.enabled)
                {
                    self.report(e)
                }
            }
            QuickInputTranslate => {
                if let Err(e) = self.quick_input(String::new(), true) {
                    self.report(e)
                }
            }
            SelectionCopyTranslate => {
                let backend = self.desktop();
                let job = self.runtime().spawn_blocking(move || backend.selection());
                self.owner.run(move || {
                    spawn(async move {
                        let result = match job.await {
                            Ok(Ok(SelectionOutcome::Selected { text, .. })) => {
                                self.quick_input(text, false)
                            }
                            Ok(Ok(SelectionOutcome::Empty { clipboard_preview })) => {
                                self.quick_input(clipboard_preview.unwrap_or_default(), true)
                            }
                            Ok(Err(e)) => Err(e),
                            Err(e) => {
                                self.report(e);
                                return;
                            }
                        };
                        if let Err(e) = result {
                            self.report(e);
                        }
                    })
                });
            }
            ScreenshotTextTranslate | ScreenshotOverlayTranslate => {
                let delay =
                    self.photo.surface.open.get_untracked() || self.selector.open.get_untracked();
                self.photo.surface.close();
                self.selector.close();
                let backend = self.desktop();
                let token = self.selector.begin();
                let overlay = action == ScreenshotOverlayTranslate
                    || self.config.with_untracked(|c| {
                        c.screenshot_mode == ScreenshotTranslateMode::ImageOverlay
                    });
                self.owner.run(move || {
                    spawn(async move {
                        if delay {
                            timer(Duration::from_millis(100)).await;
                        }
                        let result = self
                            .runtime()
                            .spawn_blocking(move || {
                                let monitors = backend.monitors()?;
                                let image = backend.capture(CaptureTarget::CursorMonitor)?;
                                let monitor = *monitors
                                    .iter()
                                    .find(|m| m.bounds.contains(image.screen_origin_px))
                                    .ok_or(CaptureError::NoMonitors)?;
                                Ok::<_, CaptureError>((monitors, image, monitor))
                            })
                            .await;
                        if token.is_cancelled() {
                            return;
                        }
                        match result {
                            Ok(Ok((monitors, image, monitor))) => {
                                self.frozen.replace(Some(Arc::new(image)));
                                self.overlay.replace(overlay);
                                self.selector
                                    .show(frame(monitor.bounds, monitor, &monitors));
                                self.monitors.replace(monitors);
                            }
                            Ok(Err(e)) => self.report(e),
                            Err(e) => self.report(e),
                        }
                    })
                });
            }
        }
    }

    pub(crate) fn register(self, keys: &KeybindingsConfig) -> BTreeMap<ActionId, ShortcutIssue> {
        let mut errors = BTreeMap::new();
        if let Err(failures) = self.services.with(|s| s.hotkeys.update_hotkeys(keys)) {
            for e in failures {
                match &e {
                    CaptureError::HotkeyOccupied { action, hotkey } => {
                        errors.insert(*action, ShortcutIssue::Occupied(hotkey.clone()));
                    }
                    CaptureError::InvalidHotkey { action, .. }
                    | CaptureError::HotkeyFailed { action, .. } => {
                        errors.insert(*action, ShortcutIssue::Registration(e));
                    }
                    _ => {
                        self.notice.set(self.describe(&e));
                        errors.insert(ActionId::OpenSettings, ShortcutIssue::Registration(e));
                    }
                }
            }
        }
        errors
    }

    pub(crate) fn assign(self, keys: KeybindingsConfig) {
        if let Err(HotkeyError::Conflict {
            first,
            second,
            hotkey,
        }) = keys.check_conflicts()
        {
            let msg = ShortcutIssue::Conflict(hotkey);
            self.hotkey_errors
                .set(BTreeMap::from([(first, msg.clone()), (second, msg)]));
            return;
        }
        let old = self.config.get_untracked().keybindings;
        let mut errors = self.register(&keys);
        // 启动时可能有多个组合键被占用，允许用户逐项改掉。
        let changed_failed = errors
            .keys()
            .any(|id| old.bindings.get(id) != keys.bindings.get(id));
        if !changed_failed
            && (errors.is_empty()
                || self.hotkey_errors.with_untracked(|previous| {
                    errors
                        .iter()
                        .all(|(id, error)| previous.get(id) == Some(error))
                }))
        {
            if let Err(e) = self.change(|c| c.keybindings = keys) {
                self.notice.set(e);
                errors.extend(self.register(&old));
            }
        } else {
            errors.extend(self.register(&old));
        }
        self.hotkey_errors.set(errors);
    }

    pub(crate) fn record(self, key: Result<HotkeySpec, HotkeyError>) {
        let Some(id) = self.recording.get_untracked() else {
            return;
        };
        self.recording.set(None);
        match key {
            Ok(spec) => {
                let mut keys = self.config.get_untracked().keybindings;
                keys.bindings.insert(id, Some(spec));
                self.assign(keys);
            }
            Err(e) => self
                .hotkey_errors
                .set(BTreeMap::from([(id, ShortcutIssue::Invalid(e))])),
        }
    }
}

pub(crate) fn listen(app: AppStore) -> Result<(), String> {
    let errors = app.register(&app.config.get_untracked().keybindings);
    if !errors.is_empty() {
        app.hotkey_errors.set(errors);
        app.settings();
    }
    app.services
        .with(|s| s.hotkeys.hotkey_events().map(|_| ()))
        .map_err(|e| app.describe(&e))?;
    desktop::on_reopen(move || app.settings());
    let watching = computed(move || app.config.with(|c| c.clipboard_watch.enabled));
    let logo = ImageSrc::svg_markup(fox::LOGO_SVG);
    effect(move || {
        let mut menu = Vec::new();
        for (action, title) in ACTIONS {
            if action == ActionId::ScreenshotOverlayTranslate {
                continue;
            }
            let mut item = MenuItem::new(app.text(title)).on_select(move || app.dispatch(action));
            if action == ActionId::ToggleClipboardWatch {
                item = item.checked(watching.get());
            }
            menu.push(item);
        }
        if let Some(update) = app.updates.available.get() {
            menu.push(MenuItem::separator());
            menu.push(
                MenuItem::new(app.message("发现新版本 v{}", &[&update.version]))
                    .on_select(move || app.show_updates()),
            );
        }
        menu.push(MenuItem::separator());
        menu.push(MenuItem::new(app.text("退出")).on_select(desktop::quit));
        set_tray(
            tray()
                .icon(logo.clone())
                .tooltip("FoxGloss")
                .menu(menu)
                .on_click(move |_| app.settings()),
        );
    });
    let backend = app.desktop();
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let poll = app.runtime().spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(15));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let event = match backend.poll_clipboard() {
                Ok(None) => continue,
                Ok(Some(ClipboardEvent::Copy(text) | ClipboardEvent::DoubleCopy(text))) => Ok(text),
                Err(e) => Err(e),
            };
            if tx.send(event).await.is_err() {
                break;
            }
        }
    });
    cleanup(move || poll.abort());
    spawn(async move {
        while let Some(event) = rx.recv().await {
            match event {
                Ok(text) => {
                    if let Err(e) = app.quick_input(text, false) {
                        app.report(e);
                    }
                }
                Err(e) => {
                    log::error!("{e}");
                    app.notice.set(app.describe(&e));
                }
            }
        }
    });
    spawn(async move {
        loop {
            timer(Duration::from_millis(15)).await;
            let event = app
                .services
                .with(|s| s.hotkeys.hotkey_events().map(|rx| rx.try_recv()));
            match event {
                Ok(Ok(action)) => {
                    if app.recording.get_untracked().is_some() {
                        let keys = app.config.get_untracked().keybindings;
                        if let Some(Some(key)) = keys.bindings.get(&action) {
                            app.record(Ok(key.clone()));
                        }
                    } else {
                        app.dispatch(action);
                    }
                }
                Ok(Err(TryRecvError::Empty)) => {}
                Ok(Err(TryRecvError::Disconnected)) => {
                    app.report(app.text("快捷键线程已退出"));
                    break;
                }
                Err(e) => {
                    app.report(e);
                    break;
                }
            }
        }
    });
    Ok(())
}

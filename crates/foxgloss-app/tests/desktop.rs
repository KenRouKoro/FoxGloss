use async_trait::async_trait;
use foxgloss_app::{
    mount,
    services::{Engines, Recognizer, ReleaseSource, Services},
};
use foxgloss_capture::*;
use foxgloss_core::{
    config::{ActionId::*, *},
    geometry::CaptureRegion,
    ocr::{OcrDocument, OcrError},
    secrets::{MemorySecretStore, SecretStore},
    translation::{TranslationBatchRequest, TranslationEvent},
};
use foxgloss_llm::{CancellationToken, ConnectionTest, LlmError, TranslationEngine};
use nsh_core::{
    platform::{Idiom, Os},
    prelude::*,
};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::{Headless, Screen, TouchAction, TouchPointer};
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
    time::Duration,
};
use tempfile::TempDir;

type Test = Result<(), String>;
#[derive(Default)]
struct Device {
    update_checks: AtomicUsize,
    next_releases: Mutex<Option<Result<Vec<u8>, String>>>,
    pause_updates: Mutex<Option<Arc<tokio::sync::Notify>>>,
    secrets: Arc<MemorySecretStore>,
    clipboard: Mutex<String>,
    copy: Mutex<Option<ClipboardEvent>>,
    requests: Mutex<Vec<(TranslationBatchRequest, CancellationToken)>>,
    crops: Mutex<Vec<(Option<String>, CaptureRegion, CancellationToken)>>,
    shots: AtomicUsize,
    warms: AtomicUsize,
    preloads: Mutex<Vec<String>>,
    preload_failure: Mutex<Option<OcrError>>,
    model_state: Mutex<Option<tokio::sync::watch::Sender<bool>>>,
    next_selection: Mutex<Option<SelectionOutcome>>,
    next_reply: Mutex<Option<Result<String, LlmError>>>,
    pause_thinking: Mutex<Option<Arc<tokio::sync::Notify>>>,
    probe_failure: Mutex<Option<LlmError>>,
    keys: Mutex<KeybindingsConfig>,
}

#[async_trait]
impl ReleaseSource for Device {
    async fn releases(&self) -> Result<Vec<u8>, String> {
        let pause = self.pause_updates.lock().unwrap().take();
        let result = self.next_releases.lock().unwrap().take();
        self.update_checks.fetch_add(1, Ordering::Release);
        if let Some(pause) = pause {
            pause.notified().await;
        }
        result.unwrap_or_else(|| Ok(b"[]".to_vec()))
    }
}

#[async_trait]
impl TranslationEngine for Device {
    async fn translate_batch_stream(
        &self,
        req: TranslationBatchRequest,
        sink: tokio::sync::mpsc::Sender<TranslationEvent>,
        token: CancellationToken,
    ) -> Result<(), LlmError> {
        let request_id = req.request_id.clone();
        let item_id = req.items[0].item_id.clone();
        let text = req.items[0].source_text.clone();
        let lang = req.target_lang.clone();
        self.requests.lock().unwrap().push((req, token.clone()));
        let reply = self.next_reply.lock().unwrap().take();
        if let Some(reply) = reply {
            let translated_text = reply?;
            sink.send(TranslationEvent::ItemFinished {
                request_id,
                item_id,
                translated_text,
            })
            .await
            .map_err(|_| LlmError::ReceiverClosed)?;
            return Ok(());
        }
        let events = [
            TranslationEvent::Started {
                request_id: request_id.clone(),
                transport_used: "http2_sse".into(),
            },
            TranslationEvent::ReasoningDelta {
                request_id: request_id.clone(),
                item_id: None,
                delta: "仅供思考".into(),
            },
            TranslationEvent::ItemDelta {
                request_id: request_id.clone(),
                item_id: item_id.clone(),
                delta: format!("{lang} 译文 "),
            },
            TranslationEvent::ItemDelta {
                request_id,
                item_id,
                delta: text,
            },
        ];
        for event in events {
            let thinking = matches!(event, TranslationEvent::ReasoningDelta { .. });
            sink.send(event)
                .await
                .map_err(|_| LlmError::ReceiverClosed)?;
            if thinking {
                let pause = self.pause_thinking.lock().unwrap().take();
                if let Some(pause) = pause {
                    tokio::select! {
                        _ = token.cancelled() => return Err(LlmError::Cancelled),
                        _ = pause.notified() => {}
                    }
                }
            }
        }
        token.cancelled().await;
        Err(LlmError::Cancelled)
    }
    async fn warmup(&self, _: &str) -> Result<(), LlmError> {
        self.warms.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn test_model_connection(
        &self,
        id: &str,
        _: CancellationToken,
    ) -> Result<ConnectionTest, LlmError> {
        assert!(!id.is_empty());
        if let Some(e) = self.probe_failure.lock().unwrap().take() {
            return Err(e);
        }
        Ok(ConnectionTest {
            transport_used: "ws".into(),
            ttft: Duration::from_millis(43),
        })
    }
}

#[async_trait]
impl Recognizer for Device {
    fn model_loaded(&self, _source: &str) -> Option<tokio::sync::watch::Receiver<bool>> {
        let (send, recv) = tokio::sync::watch::channel(false);
        *self.model_state.lock().unwrap() = Some(send);
        Some(recv)
    }

    fn preload(&self, source: &str) -> Result<(), OcrError> {
        self.preloads.lock().unwrap().push(source.into());
        self.preload_failure
            .lock()
            .unwrap()
            .take()
            .map_or(Ok(()), Err)
    }

    async fn read(
        &self,
        source: Option<&str>,
        region: &CaptureRegion,
        token: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        self.crops
            .lock()
            .unwrap()
            .push((source.map(String::from), region.clone(), token.clone()));
        if source == Some("wait") {
            token.cancelled().await;
            return Err(OcrError::Cancelled);
        }
        Ok(OcrDocument {
            provider_id: source.unwrap_or("windows_media_ocr").into(),
            full_text: if source.is_some() {
                "再次识别"
            } else {
                "初次识别"
            }
            .into(),
            lines: vec![],
            blocks: vec![],
            elapsed_ms: 2,
        })
    }
}

impl CaptureBackend for Device {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, CaptureError> {
        let bounds = PixelRect::new(0, 0, 1440, 960);
        Ok(vec![MonitorInfo {
            id: 1,
            bounds,
            work_area: bounds,
            scale_factor: 1.5,
            is_primary: true,
        }])
    }
    fn cursor_position(&self) -> Result<(i32, i32), CaptureError> {
        Ok((20, 40))
    }
    fn foreground_window(&self) -> Result<Option<ForegroundWindow>, CaptureError> {
        Ok(None)
    }
    fn capture(&self, target: CaptureTarget) -> Result<CaptureRegion, CaptureError> {
        assert_eq!(target, CaptureTarget::CursorMonitor);
        self.shots.fetch_add(1, Ordering::Relaxed);
        Ok(CaptureRegion {
            image_rgba: vec![127; 1440 * 960 * 4],
            width: 1440,
            height: 960,
            screen_origin_px: (0, 0),
            scale_factor: 1.5,
        })
    }
}
impl SelectionBackend for Device {
    fn selection(&self) -> Result<SelectionOutcome, CaptureError> {
        Ok(self
            .next_selection
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| SelectionOutcome::Selected {
                text: "paper".into(),
                source: SelectionSource::UiAutomation,
            }))
    }
}
impl ClipboardWatcher for Device {
    fn configure_clipboard(&self, _: ClipboardWatchConfig) -> Result<(), CaptureError> {
        Ok(())
    }
    fn poll_clipboard(&self) -> Result<Option<ClipboardEvent>, CaptureError> {
        Ok(self.copy.lock().unwrap().take())
    }
    fn write_clipboard_text(&self, text: &str) -> Result<(), CaptureError> {
        *self.clipboard.lock().unwrap() = text.into();
        Ok(())
    }
}
struct Keys(Receiver<ActionId>, Arc<Device>);
impl HotkeyBackend for Keys {
    fn hotkey_events(&self) -> Result<&Receiver<ActionId>, CaptureError> {
        Ok(&self.0)
    }
    fn update_hotkeys(&mut self, c: &KeybindingsConfig) -> Result<(), Vec<CaptureError>> {
        for (&action, k) in &c.bindings {
            if let Some(hotkey) = k
                && hotkey.key == "X"
            {
                return Err(vec![CaptureError::HotkeyOccupied {
                    action,
                    hotkey: hotkey.clone(),
                }]);
            }
        }
        *self.1.keys.lock().unwrap() = c.clone();
        Ok(())
    }
}

thread_local! { static BOOT:RefCell<Option<(AppConfig,Services)>>=const {RefCell::new(None)}; }

#[component]
fn Harness() -> impl IntoElement {
    let (config, services) = BOOT.take().unwrap();
    mount(config, services).unwrap()
}

struct Session {
    app: Headless,
    device: Arc<Device>,
    keys: mpsc::Sender<ActionId>,
    dir: TempDir,
}
impl Session {
    fn start(config: AppConfig, action: ActionId) -> Result<Self, String> {
        Self::start_on(config, action, Os::Windows)
    }
    fn start_on(config: AppConfig, action: ActionId, os: Os) -> Result<Self, String> {
        Self::launch(config, action, os, nsh_core::time::Clock::default())
    }
    fn launch(
        config: AppConfig,
        action: ActionId,
        os: Os,
        clock: nsh_core::time::Clock,
    ) -> Result<Self, String> {
        let device = Arc::new(Device::default());
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(action).unwrap();
        let service = device.clone();
        let path = dir.path().join("config.json");
        let rx = Mutex::new(Some(rx));
        let root = Root::new::<Harness>(move || {
            let fake = service.clone();
            let services = Services {
                desktop: service.clone(),
                releases: service.clone(),
                secrets: service.secrets.clone(),
                hotkeys: Box::new(Keys(rx.lock().unwrap().take().unwrap(), service.clone())),
                engines: Box::new(move |_, _| {
                    Ok(Engines {
                        translator: fake.clone(),
                        ocr: fake.clone(),
                    })
                }),
                runtime: tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                    .unwrap(),
                config_path: path.clone(),
            };
            BOOT.set(Some((config.clone(), services)));
        });
        let mut options = EngineConfig::new(root);
        options.clock = clock;
        options.environment.os = os;
        options.environment.idiom = Idiom::Desktop;
        options.viewport = size(px(1280.), px(840.));
        let mut app = Headless::start(options).unwrap();
        app.first_render()?;
        Ok(Self {
            app,
            device,
            keys: tx,
            dir,
        })
    }
    fn config(&self) -> AppConfig {
        AppConfig::load(self.dir.path().join("config.json")).unwrap()
    }
}

fn assert_visible(app: &Headless, id: &str) -> Test {
    let layout = app
        .screen()
        .layout(id)?
        .ok_or_else(|| format!("未找到 {id}"))?;
    // At fractional display scaling NSH's exact intersection comparison can report a
    // rounding difference (e.g. (250 + 127.333336) - 250) as a clipped control.
    if layout.clipped {
        let nodes = app.screen().layout_nodes();
        let target = app.screen().id(id)?;
        let mut parent = nodes.iter().find(|node| node.id == target).unwrap().parent;
        while let Some(ancestor) = nodes.iter().find(|node| node.id == parent) {
            if ancestor.clips || ancestor.scroll.is_some() {
                let visible = ancestor.bounds.intersect(&layout.bounds);
                assert!(
                    (visible.size.width.0 - layout.bounds.size.width.0).abs() < 0.001
                        && (visible.size.height.0 - layout.bounds.size.height.0).abs() < 0.001,
                    "{id} {layout:?} clipped by {:?}",
                    ancestor.bounds
                );
            }
            parent = ancestor.parent;
        }
    }
    assert!(
        !layout.hidden && layout.bounds.size.height.0 > 0. && layout.bounds.size.width.0 > 0.,
        "{id} {layout:?}"
    );
    Ok(())
}

fn horizontal_bounds(app: &Headless, target: &str) -> Result<(f32, f32), String> {
    assert_visible(app, target)?;
    let bounds = app.screen().layout(target)?.unwrap().bounds;
    Ok((bounds.origin.x.0, bounds.origin.x.0 + bounds.size.width.0))
}

fn assert_row_fits(app: &Headless, width: f32, targets: &[&str]) -> Test {
    let mut previous = 0.;
    for target in targets {
        let (left, right) = horizontal_bounds(app, target)?;
        assert!(
            left >= previous - 0.5 && right <= width + 0.5,
            "{target} spans {left}..{right}, expected within {previous}..{width}"
        );
        previous = right;
    }
    Ok(())
}

fn assert_sidebar_fits(app: &Headless) -> Test {
    use nsh_core::{ApproxTextEngine, TextEngine};
    let nodes = app.screen().layout_nodes();
    for index in 0..5 {
        let (left, right) = horizontal_bounds(app, &format!("id:tab-{index}"))?;
        let id = format!("tab-label-{index}");
        let (start, end) = horizontal_bounds(app, &format!("id:{id}"))?;
        let label = nodes
            .iter()
            .find(|node| node.test_id.as_deref() == Some(&id))
            .and_then(|node| node.text.as_ref())
            .unwrap();
        let measured = ApproxTextEngine.measure(&ApproxTextEngine.prepare(&label.text), None);
        assert!(
            start >= left && end <= right && measured.width.0 <= label.content.size.width.0 + 1.,
            "{id} {:?} needs {:?} within {left}..{right}, got {:?}",
            label.text.text,
            measured,
            label.content
        );
    }
    Ok(())
}

fn assert_text_fits(app: &Headless, caption: &str) {
    use nsh_core::{ApproxTextEngine, TextEngine};
    let nodes = app.screen().layout_nodes();
    let mut found = false;
    for text in nodes
        .iter()
        .filter_map(|node| node.text.as_ref())
        .filter(|t| t.text.text == caption)
    {
        found = true;
        let measured = ApproxTextEngine.measure(&ApproxTextEngine.prepare(&text.text), None);
        assert!(
            measured.width.0 <= text.content.size.width.0 + 1.,
            "{caption} needs {:?} but got {:?}",
            measured.width,
            text.content
        );
    }
    assert!(found, "{caption} was not rendered");
}

fn chinese_config() -> AppConfig {
    AppConfig {
        ui_language: UiLanguage::ZhCn,
        ..AppConfig::default()
    }
}

fn configured() -> AppConfig {
    let mut config = chinese_config();
    config.model_profiles.push(serde_json::from_value(serde_json::json!({
        "id":"m","name":"测试模型","model":"model","provider":"open_ai_responses",
        "supports_vision":true,"fallback_model_ids":[],
        "transport":{"mode":"auto_ws_then_http","ws":{"endpoint":"wss://example.invalid",
        "protocol_preset":{"type":"open_ai_responses"},"extra_headers":[],"subprotocols":[],
        "heartbeat_interval_secs":10,"idle_disconnect_secs":60,"enable_warmup":true}},
        "reasoning":{"mode":"enabled","expose_reasoning_stream":true,"wire_style":{"style":"open_ai_responses_effort"}}
    })).unwrap());
    config.agent_profiles.push(AgentProfile {
        id: "a".into(),
        name: "文档翻译".into(),
        model_profile_id: "m".into(),
        prompt_template: "翻译".into(),
        reasoning_override: None,
        glossary: vec![],
        batch_policy: Default::default(),
    });
    config.default_agent_profile_id = Some("a".into());
    config
}

#[test]
fn quick_stream_edit_copy_and_blur() -> Test {
    let mut s = Session::start(configured(), SelectionCopyTranslate)?;
    let app = &mut s.app;
    app.wait_for("zh-CN 译文 paper")?;
    app.wait_for("H2")?;
    assert!(!app.shows("仅供思考"));
    app.set_viewport(size(px(420.), px(280.)))?;
    app.wait(Duration::from_millis(250))?;
    for id in [
        "id:translation",
        "id:pin",
        "id:expand-original",
        "id:copy-translation",
        "label:目标语言",
        "推理重译",
    ] {
        assert_visible(app, id)?;
    }
    app.press("思考过程")?;
    app.wait_for("仅供思考")?;
    let language_bounds = app.screen().layout("label:目标语言")?.unwrap().bounds;
    app.press("id:copy-translation")?;
    app.wait_for("已复制")?;
    assert_eq!(
        app.screen().layout("label:目标语言")?.unwrap().bounds,
        language_bounds
    );
    assert_eq!(*s.device.clipboard.lock().unwrap(), "zh-CN 译文 paper");
    app.press("id:expand-original")?;
    app.type_text("id:original", "s")?;
    app.right_click("id:original")?;
    app.wait_for("id:field-edit-menu")?;
    app.press("全选")?;
    app.wait_for_gone("id:field-edit-menu", Duration::from_secs(1))?;
    app.submit("id:original")?;
    app.wait_for("zh-CN 译文 papers")?;
    assert!(s.device.requests.lock().unwrap()[0].1.is_cancelled());
    app.press("label:目标语言")?;
    app.press("英语")?;
    app.wait_for("en 译文 papers")?;
    app.press("id:pin")?;
    app.wait(Duration::from_millis(175))?;
    s.keys.send(OpenSettings).unwrap();
    app.wait_for("id:tab-0")?;
    assert!(app.window_state("quick_translate")?.is_some());
    assert!(
        !s.device
            .requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .is_cancelled()
    );
    app.press("id:pin")?;
    app.press("id:tab-4")?;
    app.wait_for_gone("id:pin", Duration::from_secs(2))?;
    assert!(
        s.device
            .requests
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .is_cancelled()
    );
    assert!(app.window_state("settings")?.is_some());
    Ok(())
}

fn select(app: &mut Headless) -> Test {
    app.wait_for("id:capture-area")?;
    app.touch(&[TouchPointer::new(
        1,
        vec![
            TouchAction::Down {
                target: "id:capture-area".into(),
                position: Some(point(px(120.), px(80.))),
            },
            TouchAction::Move {
                position: point(px(20.), px(40.)),
            },
        ],
    )])?;
    app.wait_for("X 30  Y 60   150 × 60 px")?;
    app.touch(&[TouchPointer::new(1, vec![TouchAction::Up])])
}

#[test]
fn screenshot_frame_covers_the_window_without_insetting_the_crop() -> Test {
    let mut config = configured();
    config.theme.frame = ThemeFrame::Borderless;
    let mut s = Session::start(config, ScreenshotTextTranslate)?;
    let app = &mut s.app;
    app.wait_for("id:capture-area")?;
    let area = app.screen().layout("id:capture-area")?.unwrap();
    assert_visible(app, "id:capture-frame")?;
    assert_eq!(app.screen().layout("id:capture-frame")?, Some(area));
    app.touch(&[TouchPointer::new(
        1,
        vec![
            TouchAction::Down {
                target: "id:capture-area".into(),
                position: Some(point(px(0.), px(0.))),
            },
            TouchAction::Move {
                position: point(px(40.), px(20.)),
            },
        ],
    )])?;
    app.wait_for("X 0  Y 0   60 × 30 px")?;
    assert_eq!(app.screen().layout("id:capture-frame")?, Some(area));
    app.touch(&[TouchPointer::new(1, vec![TouchAction::Up])])?;
    app.wait_for("zh-CN 译文 初次识别")?;
    assert!(app.screen().layout("id:capture-frame")?.is_none());
    let crops = s.device.crops.lock().unwrap();
    let crop = &crops[0].1;
    assert_eq!(crop.screen_origin_px, (0, 0));
    assert_eq!((crop.width, crop.height), (60, 30));
    assert!(crop.image_rgba.iter().all(|&byte| byte == 127));
    Ok(())
}

#[test]
fn screenshot_uses_frozen_region_and_retranslates() -> Test {
    let mut s = Session::start(configured(), ScreenshotTextTranslate)?;
    let app = &mut s.app;
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    assert_eq!(*s.device.clipboard.lock().unwrap(), "初次识别");
    assert!(!app.screen().enabled("id:overlay-mode")?);
    let editor = app.screen().id("id:original")?;
    for (w, h) in [
        (510., 312.),
        (540., 380.),
        (719., 380.),
        (720., 380.),
        (820., 380.),
    ] {
        app.set_viewport(size(px(w), px(h)))?;
        app.wait(Duration::from_millis(210))?;
        assert_eq!(app.screen().id("id:original")?, editor);
        for id in [
            "id:original",
            "id:translation",
            "id:overlay-mode",
            "label:OCR 源",
            "label:翻译 Agent",
            "id:pin",
            "label:调整分栏大小",
            "label:关闭",
            "id:copy-translation",
            "复制原文",
            "label:目标语言",
            "重译",
        ] {
            assert_visible(app, id)?;
        }
        let original = app.screen().layout("id:original")?.unwrap().bounds;
        let translation = app.screen().layout("id:translation")?.unwrap().bounds;
        assert!(original.origin.y + original.size.height < translation.origin.y);
        if w == 540. || w == 820. {
            app.drag(
                "label:调整分栏大小",
                point(px(0.), px(24.)),
                Default::default(),
            )?;
            let resized = app.screen().layout("id:original")?.unwrap().bounds;
            assert!(resized.size.height > original.size.height);
            assert_visible(app, "id:translation")?;
        }
    }
    app.press("label:OCR 源")?;
    app.press("PaddleOCR ONNX")?;
    app.wait_for("zh-CN 译文 再次识别")?;
    assert_eq!(*s.device.clipboard.lock().unwrap(), "再次识别");
    {
        let calls = s.device.crops.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0.as_deref(), Some("paddle_ocr_onnx"));
        assert_eq!(calls[0].1, calls[1].1);
        assert_eq!(calls[0].1.screen_origin_px, (30, 60));
        assert_eq!((calls[0].1.width, calls[0].1.height), (150, 60));
    }
    assert_eq!(s.device.shots.load(Ordering::Relaxed), 1);
    assert_eq!(s.device.warms.load(Ordering::Relaxed), 1);
    app.type_text("id:original", "修订")?;
    app.set_viewport(size(px(540.), px(380.)))?;
    assert_eq!(
        app.screen().input_text("id:original")?,
        Some("再次识别修订")
    );
    app.press_key("ctrl+enter")?;
    app.wait_for("zh-CN 译文 再次识别修订")?;
    assert_eq!(*s.device.clipboard.lock().unwrap(), "再次识别");
    app.press("复制原文")?;
    assert_eq!(*s.device.clipboard.lock().unwrap(), "再次识别修订");
    app.press_key("escape")?;
    app.wait_for_gone("id:original", Duration::from_secs(1))?;
    assert!(!app.quit());
    Ok(())
}

#[test]
fn screenshot_auto_copy_can_be_disabled_and_thinking_ends_on_first_text() -> Test {
    let mut c = configured();
    c.model_profiles[0].reasoning.expose_reasoning_stream = false;
    let mut s = Session::start(c, OpenSettings)?;
    s.app.wait_for("id:auto-copy-ocr")?;
    s.app.press("id:auto-copy-ocr")?;
    assert!(!s.config().auto_copy_ocr_text);
    *s.device.clipboard.lock().unwrap() = "keep".into();
    let pause = Arc::new(tokio::sync::Notify::new());
    *s.device.pause_thinking.lock().unwrap() = Some(pause.clone());
    s.keys.send(ScreenshotTextTranslate).unwrap();
    select(&mut s.app)?;
    s.app.wait_for("正在思考")?;
    assert!(!s.app.shows("思考过程"));
    assert!(!s.app.shows("仅供思考"));
    pause.notify_one();
    s.app.wait_for("zh-CN 译文 初次识别")?;
    assert!(!s.app.shows("正在思考"));
    assert_eq!(*s.device.clipboard.lock().unwrap(), "keep");
    Ok(())
}

#[test]
fn thinking_stream_is_visible_then_collapsed() -> Test {
    let mut s = Session::start(configured(), QuickInputTranslate)?;
    let app = &mut s.app;
    app.wait_for("id:original")?;
    let pause = Arc::new(tokio::sync::Notify::new());
    *s.device.pause_thinking.lock().unwrap() = Some(pause.clone());
    app.type_text("id:original", "thinking")?;
    app.submit("id:original")?;
    app.wait_for("正在思考")?;
    app.wait_for("思考过程")?;
    app.wait_for("仅供思考")?;
    pause.notify_one();
    app.wait_for("zh-CN 译文 thinking")?;
    app.wait(Duration::from_millis(220))?;
    assert!(app.shows("思考过程"));
    assert!(!app.shows("仅供思考"));
    Ok(())
}

#[test]
fn screenshot_content_stretches_with_text_and_respects_screen_limit() -> Test {
    let mut config = configured();
    config.model_profiles[0].reasoning.expose_reasoning_stream = false;
    let mut s = Session::start(config, ScreenshotTextTranslate)?;
    let app = &mut s.app;
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    let initial_source = app.screen().layout("id:original")?.unwrap().bounds;
    app.clear("id:original")?;
    let long = (0..80)
        .map(|i| format!("第 {i} 行原文内容，用来验证自动拉伸。"))
        .collect::<Vec<_>>()
        .join("\n");
    app.type_text("id:original", &long)?;
    app.wait(Duration::from_millis(220))?;
    let state = app.window_state("screenshot_translate")?.unwrap();
    let stretched_source = app.screen().layout("id:original")?.unwrap().bounds;
    let source_pane = app.screen().layout("id:source-pane")?.unwrap().bounds;
    let result_pane = app.screen().layout("id:result-pane")?.unwrap().bounds;
    assert!(state.bounds.size.height.0 > 380.);
    assert!(stretched_source.size.height > initial_source.size.height);
    assert!((source_pane.size.height.0 - result_pane.size.height.0).abs() <= 1.);
    assert!(state.bounds.size.height.0 <= 720. + 1.);
    Ok(())
}

#[test]
fn quick_stopping_while_thinking_clears_the_indicator() -> Test {
    let mut s = Session::start(configured(), QuickInputTranslate)?;
    s.app.wait_for("id:original")?;
    *s.device.pause_thinking.lock().unwrap() = Some(Arc::default());
    s.app.type_text("id:original", "test")?;
    s.app.submit("id:original")?;
    s.app.wait_for("正在思考")?;
    s.app.press("label:停止生成")?;
    s.app.wait_for("已停止")?;
    assert!(!s.app.shows("正在思考"));
    s.app.press("label:重新翻译")?;
    s.app.wait_for("zh-CN 译文 test")?;
    assert!(!s.app.shows("正在思考"));
    Ok(())
}

#[test]
fn empty_selection_preview_and_retry() -> Test {
    let mut s = Session::start(configured(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    *s.device.next_selection.lock().unwrap() = Some(SelectionOutcome::Empty {
        clipboard_preview: Some("previous copy".into()),
    });
    tray_event(app, menu(app.screen(), "划词翻译").id);
    app.wait_for("id:original")?;
    assert_eq!(
        app.screen().input_text("id:original")?,
        Some("previous copy")
    );
    assert!(s.device.requests.lock().unwrap().is_empty());
    *s.device.next_reply.lock().unwrap() = Some(Err(LlmError::HttpStatus(429)));
    app.submit("id:original")?;
    app.wait_for("HTTP 请求失败，状态码 429")?;
    assert!(!app.screen().enabled("id:copy-translation")?);
    *s.device.next_reply.lock().unwrap() = Some(Ok("上次复制".into()));
    app.press("label:重新翻译")?;
    app.wait_for("上次复制")?;
    assert!(!app.shows("HTTP 请求失败，状态码 429"));
    app.wait_for("label:重新翻译")?;
    app.press("id:copy-translation")?;
    assert_eq!(*s.device.clipboard.lock().unwrap(), "上次复制");
    Ok(())
}

#[test]
fn settings_model_and_keyring() -> Test {
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    let light = app
        .screen()
        .view_style("id:tab-0")?
        .unwrap()
        .background_color;
    app.press("id:theme")?;
    app.wait(Duration::from_millis(295))?;
    assert_ne!(
        light,
        app.screen()
            .view_style("id:tab-0")?
            .unwrap()
            .background_color
    );
    app.press("无边框")?;
    app.press("Koro")?;
    app.wait(Duration::from_millis(285))?;
    let koro = foxui_nsh::Palette::Koro
        .tokens(foxui_nsh::Frame::Borderless)
        .color("card")
        .unwrap()
        .dark;
    assert_eq!(
        app.screen()
            .view_style("id:settings-paper")?
            .unwrap()
            .background_color,
        Some(nsh_core::Color::from(koro).0)
    );
    app.press("id:tab-1")?;
    app.press("新增模型")?;
    app.set_viewport(size(px(760.), px(560.)))?;
    app.wait(Duration::from_millis(350))?;
    for id in [
        "id:save",
        "id:api-key",
        "label:HTTP 端点",
        "label:模型 ID",
        "id:tab-0",
        "id:test-connection",
        "label:传输模式",
    ] {
        assert_visible(app, id)?;
    }
    app.type_text("label:模型 ID", "local-model")?;
    app.type_text("id:api-key", "temporary-test-value")?;
    app.clear("label:HTTP 端点")?;
    app.type_text("label:HTTP 端点", "https://example.invalid")?;
    app.press("id:test-connection")?;
    app.wait_for("已保存，连接成功 · 新模型 · ws · TTFT 43 ms")?;
    *s.device.probe_failure.lock().unwrap() = Some(LlmError::Timeout("首字节"));
    app.press("id:test-connection")?;
    app.wait_for("已保存，连接失败，等待首字节超时")?;
    assert!(!app.shows("已保存，连接成功 · 新模型 · ws · TTFT 43 ms"));
    app.press("id:tab-2")?;
    app.press("新增 Agent")?;
    app.press("添加术语")?;
    app.type_text("label:原词", "ink")?;
    app.type_text("label:译名", "墨水")?;
    app.press("id:save")?;
    app.press("id:tab-3")?;
    app.wait_for("Windows Media OCR 语言")?;
    app.press("id:tab-4")?;
    app.wait_for("text:https://license.foxdenlab.dev/licenses/lgpl3-oc-1.0/")?;
    app.wait_for("Google Material Icons Outlined  ·  Apache-2.0")?;
    app.wait_for("PP-OCRv5 / OAR-OCR  ·  Apache-2.0")?;
    app.wait_for("ONNX Runtime  ·  MIT")?;
    app.wait_for("unicode-ident  ·  (MIT OR Apache-2.0) AND Unicode-3.0")?;
    app.press("图标声明")?;
    app.wait_until(
        "展开 Apache 2.0 许可全文",
        Duration::from_secs(2),
        |screen| {
            screen.texts().iter().any(|body| {
                body.trim_start().starts_with("Apache License") && body.contains("Version 2.0")
            })
        },
    )?;
    app.press("ONNX Runtime 许可全文")?;
    app.wait_until(
        "展开 ONNX Runtime MIT 许可全文",
        Duration::from_secs(2),
        |screen| {
            screen
                .texts()
                .iter()
                .any(|body| body.contains("Copyright (c) Microsoft Corporation"))
        },
    )?;
    app.press("Unicode 许可声明")?;
    app.wait_until(
        "展开 Unicode 3.0 许可声明",
        Duration::from_secs(2),
        |screen| {
            screen
                .texts()
                .iter()
                .any(|body| body.contains("UNICODE LICENSE V3"))
        },
    )?;
    let c = s.config();
    assert_eq!(c.theme.appearance, ThemeAppearance::Dark);
    assert_eq!(c.theme.frame, ThemeFrame::Borderless);
    assert_eq!(c.theme.palette, ThemePalette::Koro);
    assert_eq!(c.agent_profiles[0].glossary[0].target, "墨水");
    assert_eq!(c.model_profiles[0].model, "local-model");
    let reference = c.model_profiles[0].secret_ref.as_deref().unwrap();
    assert_eq!(
        s.device.secrets.get(reference).unwrap(),
        "temporary-test-value"
    );
    assert!(
        !std::fs::read_to_string(s.dir.path().join("config.json"))
            .unwrap()
            .contains("temporary-test-value")
    );
    Ok(())
}

#[test]
fn model_probe_saves_only_the_selected_draft() -> Test {
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.press("id:tab-1")?;
    app.press("新增模型")?;
    app.press("新增模型")?;
    app.clear("label:配置名称")?;
    app.type_text("label:配置名称", "未完成")?;
    app.type_text("id:api-key", "not-saved")?;
    app.press("新增模型")?;
    app.clear("label:配置名称")?;
    app.type_text("label:配置名称", "DeepSeek")?;
    app.press("label:服务商")?;
    app.press("DeepSeek")?;
    assert_eq!(
        app.screen().input_text("label:HTTP 端点")?,
        Some("https://api.deepseek.com/chat/completions")
    );
    app.press("id:test-connection")?;
    app.wait_for("请填写「DeepSeek」的模型 ID")?;
    app.type_text("label:模型 ID", " deepseek-v4-flash ")?;
    assert!(!app.shows("请填写「DeepSeek」的模型 ID"));
    app.clear("label:HTTP 端点")?;
    app.type_text("label:HTTP 端点", "https://api.deepseek.com/")?;
    app.type_text("id:api-key", "selected-test-key")?;
    app.press("id:test-connection")?;
    app.wait_for("已保存，连接成功 · DeepSeek · ws · TTFT 43 ms")?;
    let saved = AppConfig::load(s.dir.path().join("config.json")).unwrap();
    assert_eq!(saved.model_profiles.len(), 1);
    let model = &saved.model_profiles[0];
    assert_eq!(model.model, "deepseek-v4-flash");
    assert_eq!(model.provider, ProviderKind::DeepSeek);
    assert_eq!(
        model.transport.http_endpoint.as_deref(),
        Some("https://api.deepseek.com/chat/completions")
    );
    assert_eq!(
        model.reasoning.wire_style,
        foxgloss_core::reasoning::ReasoningWireStyle::ThinkingTypeObject
    );
    assert_eq!(
        s.device
            .secrets
            .get(model.secret_ref.as_ref().unwrap())
            .unwrap(),
        "selected-test-key"
    );
    app.press_key("ctrl+s")?;
    app.wait_for("请填写「未完成」的模型 ID")?;
    assert_eq!(app.screen().input_text("label:配置名称")?, Some("未完成"));
    app.type_text("label:模型 ID", "completed")?;
    assert!(!app.shows("请填写「未完成」的模型 ID"));
    app.press("id:save")?;
    app.wait_for("已保存")?;
    let saved = s.config();
    assert_eq!(saved.model_profiles.len(), 2);
    assert_eq!(saved.model_profiles[1], *model);
    Ok(())
}

#[test]
fn model_provider_defaults_preserve_custom_endpoints() -> Test {
    use foxgloss_llm::catalog::default_endpoint;
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.press("id:tab-1")?;
    app.press("新增模型")?;
    let endpoint = "label:HTTP 端点";
    assert_eq!(
        app.screen().input_text(endpoint)?,
        default_endpoint(ProviderKind::OpenAiResponses)
    );
    app.press("label:传输模式")?;
    app.press("仅 WebSocket")?;
    assert_eq!(
        app.screen().input_text("label:WebSocket 端点")?,
        Some("wss://api.openai.com/v1/responses")
    );
    app.press("label:传输模式")?;
    app.press("仅 HTTP SSE")?;
    assert!(!app.shows("label:WebSocket 端点"));
    for (label, provider) in [
        (
            "OpenAI Chat Completions",
            ProviderKind::OpenAiChatCompletions,
        ),
        ("Qwen", ProviderKind::Qwen),
        ("Gemini", ProviderKind::Gemini),
        ("OpenAI 兼容", ProviderKind::OpenAiCompatible),
    ] {
        app.press("label:服务商")?;
        app.press(label)?;
        assert_eq!(
            app.screen().input_text(endpoint)?,
            Some(default_endpoint(provider).unwrap_or_default())
        );
    }
    app.press("id:fetch-models")?;
    app.wait_for("请先填写 HTTP 端点")?;
    app.type_text(
        endpoint,
        "https://gateway.invalid/custom/v1/chat/completions",
    )?;
    app.press("label:服务商")?;
    app.press("DeepSeek")?;
    assert_eq!(
        app.screen().input_text(endpoint)?,
        Some("https://gateway.invalid/custom/v1/chat/completions")
    );
    Ok(())
}

#[test]
fn models_fetch_search_and_select_before_saving() -> Test {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!(
        "http://{}/team/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let (tx, rx) = mpsc::channel();
    let upstream = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut headers = String::new();
        let mut input = BufReader::new(&socket);
        while !headers.ends_with("\r\n\r\n") {
            assert!(input.read_line(&mut headers).unwrap() > 0);
        }
        assert!(headers.starts_with("GET /team/v1/models HTTP/1.1"));
        assert!(
            headers
                .to_lowercase()
                .contains("authorization: bearer unsaved-key")
        );
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        let body = r#"{"data":[{"id":"fox-general"},{"id":"fox-flash"},{"id":"fox-flash"}]}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.press("id:tab-1")?;
    app.press("新增模型")?;
    app.set_viewport(size(px(680.), px(480.)))?;
    app.clear("label:HTTP 端点")?;
    app.type_text("label:HTTP 端点", &endpoint)?;
    app.type_text("id:api-key", "unsaved-key")?;
    app.press("id:fetch-models")?;
    app.wait_for("正在拉取模型…")?;
    assert!(!app.screen().enabled("id:fetch-models")?);
    assert!(!app.screen().enabled("id:test-connection")?);
    tx.send(()).unwrap();
    app.wait_for("已拉取 2 个模型")?;
    upstream.join().unwrap();
    assert!(!s.dir.path().join("config.json").exists());
    assert_eq!(app.screen().input_text("label:模型 ID")?, Some(""));
    app.wait_for("id:upstream-search")?;
    let (start, end) = horizontal_bounds(app, "label:上游模型")?;
    assert!(
        end - start > 350. && end <= 680.,
        "Upstream model picker spans {start}..{end}"
    );
    app.type_text("label:搜索模型 ID", "not-found")?;
    app.wait_for("没有匹配的模型")?;
    app.clear("id:upstream-search")?;
    app.type_text("id:upstream-search", "flash")?;
    app.press("fox-flash")?;
    assert_eq!(app.screen().input_text("label:模型 ID")?, Some("fox-flash"));
    app.wait(Duration::from_millis(250))?;
    for target in [
        "label:上游模型",
        "id:fetch-models",
        "id:test-connection",
        "id:save",
    ] {
        assert_visible(app, target)?;
    }
    app.type_text("label:模型 ID", "-custom")?;
    app.clear("id:api-key")?;
    assert!(!app.shows("label:上游模型"));
    app.press("id:save")?;
    app.wait_for("已保存")?;
    assert_eq!(s.config().model_profiles[0].model, "fox-flash-custom");
    Ok(())
}

#[test]
fn changing_model_while_fetching_discards_the_result() -> Test {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.press("id:tab-1")?;
    app.press("新增模型")?;
    app.clear("label:HTTP 端点")?;
    app.type_text(
        "label:HTTP 端点",
        &format!("http://{}/v1", listener.local_addr().unwrap()),
    )?;
    app.press("id:fetch-models")?;
    app.wait_for("正在拉取模型…")?;
    app.press("新增模型")?;
    drop(listener);
    app.wait(Duration::from_millis(180))?;
    assert!(app.screen().enabled("id:fetch-models")?);
    assert!(!app.shows("label:上游模型"));
    assert!(
        !app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("拉取失败"))
    );
    Ok(())
}

fn new_release() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!([{
        "tag_name": "v99.1.0", "draft": false, "prerelease": false,
        "assets": [
            {"name":"FoxGloss-99.1.0-windows-x64.zip"},
            {"name":"FoxGloss-99.1.0-windows-x64-offline.zip"}
        ]
    }]))
    .unwrap()
}

#[test]
fn updates_respect_saved_opt_out_and_manual_checks_across_pages() -> Test {
    let mut config = english_config();
    config.auto_check_updates = false;
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-4")?;
    app.press("id:tab-4")?;
    app.wait_for("Automatic checks are off")?;
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 0);
    let pause = Arc::new(tokio::sync::Notify::new());
    *s.device.pause_updates.lock().unwrap() = Some(pause.clone());
    *s.device.next_releases.lock().unwrap() = Some(Ok(new_release()));
    app.press("id:check-updates")?;
    app.wait_for("Checking for updates…")?;
    assert!(!app.screen().enabled("id:check-updates")?);
    app.press("id:tab-0")?;
    pause.notify_one();
    app.wait_for("id:available-update")?;
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 1);
    app.press("id:available-update")?;
    app.wait_for("Version 99.1.0 is available")?;
    assert_visible(app, "id:download-update")?;
    assert_visible(app, "id:open-release")?;
    assert_english(app);
    app.press("id:tab-0")?;
    tray_event(app, menu(app.screen(), "Version 99.1.0 is available").id);
    app.wait_for("id:open-release")?;
    *s.device.next_releases.lock().unwrap() = Some(Err("network unavailable".into()));
    app.press("id:check-updates")?;
    app.wait_for("Couldn’t check for updates. Try again later.")?;
    assert!(app.screen().enabled("id:check-updates")?);
    app.press("id:check-updates")?;
    app.wait_for("You’re up to date")?;
    assert!(!app.shows("id:open-release"));
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 3);
    app.press("id:auto-check-updates")?;
    app.wait_until("automatic check", Duration::from_secs(3), |_| {
        s.device.update_checks.load(Ordering::Acquire) == 4
    })?;
    assert!(s.config().auto_check_updates);
    s.app.press("id:auto-check-updates")?;
    assert!(!s.config().auto_check_updates);
    Ok(())
}

#[test]
fn updates_cancel_background_work_and_ignore_outdated_results() -> Test {
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-4")?;
    app.press("id:tab-4")?;
    app.wait_for("已是最新版本")?;
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 1);
    app.press("id:auto-check-updates")?;
    let pause = Arc::new(tokio::sync::Notify::new());
    *s.device.pause_updates.lock().unwrap() = Some(pause.clone());
    *s.device.next_releases.lock().unwrap() = Some(Ok(new_release()));
    app.press("id:auto-check-updates")?;
    app.wait_for("正在检查更新…")?;
    app.wait_until("background check", Duration::from_secs(3), |_| {
        s.device.update_checks.load(Ordering::Acquire) == 2
    })?;
    app.press("id:auto-check-updates")?;
    app.wait_for("自动检查已关闭")?;
    app.press("id:check-updates")?;
    app.wait_for("已是最新版本")?;
    pause.notify_one();
    app.wait(Duration::from_millis(40))?;
    assert!(!app.shows("id:open-release"));
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 3);
    assert!(!s.config().auto_check_updates);
    Ok(())
}

#[test]
fn updates_repeat_only_while_enabled() -> Test {
    let clock = nsh_core::time::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
    let mut s = Session::launch(chinese_config(), OpenSettings, Os::Windows, clock.clone())?;
    let app = &mut s.app;
    app.wait_for("id:tab-4")?;
    app.press("id:tab-4")?;
    app.wait_for("已是最新版本")?;
    let advance_day = |app: &mut Headless| -> Test {
        clock.advance_to(clock.now() + Duration::from_secs(24 * 60 * 60));
        app.run_for(Duration::ZERO)
    };
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 1);
    advance_day(app)?;
    app.wait_until("daily update check", Duration::from_secs(3), |_| {
        s.device.update_checks.load(Ordering::Acquire) == 2
    })?;
    app.press("id:auto-check-updates")?;
    advance_day(app)?;
    app.wait(Duration::from_millis(40))?;
    assert_eq!(s.device.update_checks.load(Ordering::Acquire), 2);
    app.press("id:auto-check-updates")?;
    app.wait_until("check when enabled", Duration::from_secs(3), |_| {
        s.device.update_checks.load(Ordering::Acquire) == 3
    })?;
    app.wait_for("已是最新版本")?;
    advance_day(app)?;
    app.wait_until("one new check", Duration::from_secs(3), |_| {
        s.device.update_checks.load(Ordering::Acquire) == 4
    })?;
    Ok(())
}

#[test]
fn updates_fit_small_settings_in_every_language() -> Test {
    for language in [
        UiLanguage::ZhCn,
        UiLanguage::En,
        UiLanguage::Ja,
        UiLanguage::Ko,
        UiLanguage::KoKp,
        UiLanguage::Ru,
    ] {
        let mut config = english_config();
        config.ui_language = language;
        config.auto_check_updates = false;
        let mut s = Session::start(config, OpenSettings)?;
        *s.device.next_releases.lock().unwrap() = Some(Ok(new_release()));
        let app = &mut s.app;
        app.wait_for("id:tab-4")?;
        app.set_viewport(size(px(680.), px(480.)))?;
        app.press("id:tab-4")?;
        app.press("id:check-updates")?;
        app.wait_for("id:download-update")?;
        for id in [
            "license-page-url",
            "auto-check-updates",
            "check-updates",
            "update-status",
            "download-update",
            "open-release",
        ] {
            let (left, right) = horizontal_bounds(app, &format!("id:{id}"))?;
            assert!(
                left >= 0. && right < 680.,
                "{language:?} {id} {left} {right}"
            );
        }
    }
    Ok(())
}

fn send_recorded_shortcut(app: &mut Headless, keys: &str) -> Test {
    // Recording changes the label immediately, then focuses the capture
    // area on the next animation frame. Pump the focus event before typing.
    app.wait(Duration::from_millis(40))?;
    app.press_key(keys)
}

#[test]
fn keyboard_navigation_and_hotkey_registration() -> Test {
    // NSH 0.9 的无头驱动只在 Linux 桌面模拟原始按键和焦点移动。
    let mut s = Session::start_on(configured(), OpenSettings, Os::Linux)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    app.press_key("tab")?;
    app.press_key("tab")?;
    app.press_key("down")?;
    app.wait_for("新增模型")?;
    app.press_key("down")?;
    app.wait_for("新增 Agent")?;
    app.press_key("down")?;
    app.wait_for("默认源")?;
    app.press_key("down")?;
    app.wait_for("字体声明")?;
    app.press_key("home")?;
    app.wait_for("全局快捷键")?;
    let record = "id:record-SelectionCopyTranslate";
    app.press(record)?;
    send_recorded_shortcut(app, "alt+w")?;
    app.wait_for("Alt+W 已重复绑定")?;
    assert_eq!(app.screen().count("Alt+W 已重复绑定")?, 2);
    app.press(record)?;
    send_recorded_shortcut(app, "alt+x")?;
    app.wait_for("Alt+X 已被其他程序占用")?;
    let destructive = foxui_nsh::Frame::Outlined
        .tokens()
        .color("destructive")
        .unwrap()
        .light;
    assert_eq!(
        app.screen()
            .span_style("text:Alt+X 已被其他程序占用")?
            .color,
        nsh_core::Color::from(destructive)
    );
    app.press(record)?;
    send_recorded_shortcut(app, "ctrl+shift+r")?;
    app.wait_for("Ctrl+Shift+R")?;
    assert_eq!(
        s.device.keys.lock().unwrap().bindings[&SelectionCopyTranslate]
            .as_ref()
            .unwrap()
            .to_string(),
        "Ctrl+Shift+R"
    );
    app.press("label:清空划词翻译")?;
    assert!(s.device.keys.lock().unwrap().bindings[&SelectionCopyTranslate].is_none());
    app.press("恢复默认快捷键")?;
    app.wait_for("Alt+E")?;
    assert_eq!(s.config().keybindings, KeybindingsConfig::default());
    Ok(())
}

#[test]
fn quick_double_copy_keeps_paragraphs_visible_while_thinking_and_translating() -> Test {
    let mut config = configured();
    config.clipboard_watch.enabled = true;
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    let source = "Refine DPRK Korean locale, README, and license translations\n\n\
        Align portal copy, README, section headers, and reference license translations \
        with the terminology, spelling, and spacing used throughout the document.";
    let pause = Arc::new(tokio::sync::Notify::new());
    *s.device.pause_thinking.lock().unwrap() = Some(pause.clone());
    *s.device.copy.lock().unwrap() = Some(ClipboardEvent::DoubleCopy(source.into()));
    app.wait_for("正在思考")?;
    assert_eq!(
        s.device.requests.lock().unwrap()[0].0.items[0].source_text,
        source
    );
    assert_eq!(app.screen().input_text("id:original")?, Some(source));
    app.wait(Duration::from_millis(220))?;
    assert_visible(app, "id:original")?;
    assert_visible(app, "正在思考")?;
    let original = app.screen().layout("id:original")?.unwrap().bounds;
    assert!(original.size.height.0 >= 80., "{original:?}");
    pause.notify_one();
    app.wait_for(&format!("zh-CN 译文 {source}"))?;
    app.wait(Duration::from_millis(220))?;
    assert_visible(app, "id:original")?;
    assert_visible(app, "id:translation")?;
    assert_visible(app, "id:copy-translation")?;
    let editor = app.screen().id("id:original")?;
    *s.device.next_reply.lock().unwrap() = Some(Ok("重译完成".into()));
    app.submit("id:original")?;
    app.wait_for("重译完成")?;
    assert_eq!(app.screen().id("id:original")?, editor);

    // Even the same text is a new copy. Start it at the top of a fresh native field.
    *s.device.next_reply.lock().unwrap() = Some(Ok("再次复制".into()));
    *s.device.copy.lock().unwrap() = Some(ClipboardEvent::DoubleCopy(source.into()));
    app.wait_for("再次复制")?;
    assert_ne!(app.screen().id("id:original")?, editor);
    app.press("id:expand-original")?;
    app.wait_for_gone("id:original", Duration::from_secs(1))?;
    app.press("id:expand-original")?;
    app.wait_for("id:original")?;
    assert_eq!(app.screen().input_text("id:original")?, Some(source));
    Ok(())
}

#[test]
fn quick_copy_wraps_long_lines_and_keeps_manual_window_size() -> Test {
    let mut config = configured();
    config.clipboard_watch.enabled = true;
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    let source = "复制一段没有硬换行的长文本，也需要根据当前窗口的可用宽度自动换行。".repeat(60);
    *s.device.copy.lock().unwrap() = Some(ClipboardEvent::Copy(source.clone()));
    app.wait_for("H2")?;
    app.wait(Duration::from_millis(220))?;
    assert_eq!(
        app.screen().input_text("id:original")?,
        Some(source.as_str())
    );
    let auto = app.window_state("quick_translate")?.unwrap().bounds.size;
    assert!(auto.height.0 > 280. && auto.height.0 <= 721., "{auto:?}");
    assert_visible(app, "id:original")?;
    assert_visible(app, "id:copy-translation")?;
    let manual = size(px(392.), px(235.));
    app.set_viewport(manual)?;
    app.wait(Duration::from_millis(220))?;
    assert_visible(app, "id:original")?;
    let original = app.screen().layout("id:original")?.unwrap().bounds;
    assert!(original.size.height.0 >= 50., "{original:?}");
    assert_visible(app, "id:copy-translation")?;
    *s.device.copy.lock().unwrap() = Some(ClipboardEvent::Copy("short".into()));
    app.wait_for("zh-CN 译文 short")?;
    assert!(!app.shows("id:original"));
    *s.device.copy.lock().unwrap() = Some(ClipboardEvent::Copy("first\r\nsecond\r\nthird".into()));
    app.wait_for("id:original")?;
    app.wait(Duration::from_millis(220))?;
    assert_eq!(
        app.screen().input_text("id:original")?,
        Some("first\r\nsecond\r\nthird")
    );
    assert_eq!(
        app.window_state("quick_translate")?.unwrap().bounds.size,
        manual
    );
    assert_visible(app, "id:original")?;
    assert_visible(app, "id:copy-translation")
}

#[test]
fn clipboard_stop_and_escape_while_pinned() -> Test {
    let mut c = configured();
    c.model_profiles[0].reasoning.expose_reasoning_stream = false;
    c.clipboard_watch.enabled = true;
    let mut s = Session::start(c, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    *s.device.copy.lock().unwrap() = Some(ClipboardEvent::DoubleCopy("clips".into()));
    app.wait_for("zh-CN 译文 clips")?;
    assert!(!app.shows("思考过程"));
    app.wait(Duration::from_millis(180))?;
    assert!(!app.window_state("settings")?.unwrap().focused);
    app.press("label:停止生成")?;
    assert!(s.device.requests.lock().unwrap()[0].1.is_cancelled());
    app.press("label:重新翻译")?;
    app.wait_for("zh-CN 译文 clips")?;
    app.press("id:pin")?;
    app.press_key("escape")?;
    app.wait_for_gone("id:pin", Duration::from_secs(2))?;
    assert!(s.device.requests.lock().unwrap()[1].1.is_cancelled());
    assert!(app.window_state("settings")?.is_some());
    Ok(())
}

#[test]
fn selector_cancellation_and_ocr_blur() -> Test {
    let mut c = configured();
    let mut pending = c.ocr.profiles[0].clone();
    pending.id = "wait".into();
    pending.name = "等待识别".into();
    c.ocr.profiles.push(pending);
    let mut s = Session::start(c, ScreenshotTextTranslate)?;
    let app = &mut s.app;
    app.wait_for("id:capture-area")?;
    app.right_click("id:capture-area")?;
    app.wait_for_gone("id:capture-area", Duration::from_secs(1))?;
    assert!(s.device.crops.lock().unwrap().is_empty());
    s.keys.send(ScreenshotTextTranslate).unwrap();
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    app.press("label:OCR 源")?;
    app.press("等待识别")?;
    app.wait_for("正在识别文字…")?;
    app.wait(Duration::from_millis(185))?;
    s.keys.send(OpenSettings).unwrap();
    app.wait_for("id:tab-0")?;
    app.wait_for_gone("id:original", Duration::from_secs(2))?;
    assert!(s.device.crops.lock().unwrap()[1].2.is_cancelled());
    Ok(())
}

#[test]
fn edit_key_rollback_and_delete() -> Test {
    let mut s = Session::start(configured(), OpenSettings)?;
    s.app.wait_for("id:tab-1")?;
    s.app.press("id:tab-1")?;
    s.app.type_text("id:api-key", "first-test-value")?;
    s.app.press("id:save")?;
    s.app.wait_for("已保存")?;
    let old = s.config().model_profiles[0].secret_ref.clone().unwrap();
    let path = s.dir.path().join("config.json");
    std::fs::rename(&path, s.dir.path().join("before.json")).unwrap();
    std::fs::create_dir(&path).unwrap();
    s.app.clear("id:api-key")?;
    s.app.type_text("id:api-key", "second-test-value")?;
    s.app.press("id:save")?;
    s.app.wait_for_gone("已保存", Duration::from_secs(1))?;
    assert_eq!(s.device.secrets.get(&old).unwrap(), "first-test-value");
    std::fs::remove_dir(&path).unwrap();
    s.app.press("id:save")?;
    s.app.wait_for("已保存")?;
    let new = s.config().model_profiles[0].secret_ref.clone().unwrap();
    assert!(matches!(
        s.device.secrets.get(&old),
        Err(foxgloss_core::secrets::SecretError::NotFound)
    ));
    assert_eq!(s.device.secrets.get(&new).unwrap(), "second-test-value");
    s.app.press("id:tab-2")?;
    s.app.press("删除 Agent")?;
    s.app.press("id:tab-1")?;
    s.app.press("删除模型")?;
    s.app.press("id:save")?;
    assert!(s.config().model_profiles.is_empty());
    assert!(matches!(
        s.device.secrets.get(&new),
        Err(foxgloss_core::secrets::SecretError::NotFound)
    ));
    Ok(())
}

#[test]
fn quick_input_reasoning_and_popup_blur() -> Test {
    let mut s = Session::start(configured(), QuickInputTranslate)?;
    let app = &mut s.app;
    app.wait_for("id:original")?;
    app.type_text("id:original", "new")?;
    app.submit("id:original")?;
    app.wait_for("zh-CN 译文 new")?;
    app.press("推理重译")?;
    app.wait_for("非推理")?;
    app.wait_for("zh-CN 译文 new")?;
    assert!(!app.shows("思考过程"));
    assert_eq!(
        s.device.requests.lock().unwrap()[1].0.reasoning_override,
        Some(foxgloss_core::reasoning::ReasoningMode::Disabled)
    );
    app.press("label:目标语言")?;
    app.wait_for("英语")?;
    app.wait(Duration::from_millis(170))?;
    assert!(app.window_state("quick_translate")?.is_some());
    s.keys.send(OpenSettings).unwrap();
    app.wait_for("id:tab-0")?;
    app.wait_for_gone("id:original", Duration::from_secs(1))?;
    assert!(s.device.requests.lock().unwrap()[1].1.is_cancelled());
    Ok(())
}

fn tray(screen: &Screen) -> &nsh_core::desktop::Tray {
    screen
        .commands()
        .iter()
        .rev()
        .find_map(|(_, command)| {
            if let nsh_core::Command::Desktop(command) = command
                && let nsh_core::desktop::DesktopCommand::SetTray(Some(icon)) = command.as_ref()
            {
                Some(icon)
            } else {
                None
            }
        })
        .expect("托盘图标未安装")
}

fn tray_event(app: &Headless, id: u32) {
    use nsh_core::{EventKind, EventPayload, PayloadValue, ROOT_ID};
    app.engine().control().dispatch_event(
        ROOT_ID,
        EventKind::Menu,
        EventPayload::Map(vec![("id", PayloadValue::Number(id.into()))]),
    );
}

fn menu(screen: &Screen, name: &str) -> nsh_core::desktop::MenuAction {
    tray(screen)
        .menu
        .iter()
        .find_map(|item| match item {
            nsh_core::desktop::MenuItem::Action(a) if a.label == name => Some(a.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn tray_launch_reopen_and_quit() -> Test {
    use nsh_core::desktop::{ApplicationOptions, DesktopCommand, QuitMode, WindowFrameStyle};
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../nsh.json")).unwrap();
    assert_eq!(
        ApplicationOptions::from_json(&manifest["application"])?.quit_mode,
        QuitMode::Explicit
    );
    nsh_core::access::Capabilities::from_json(&manifest["capabilities"])?;
    let mut s = Session::start(configured(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    assert_eq!(tray(app.screen()).tooltip, "FoxGloss");
    let assert_logo = |screen: &Screen| {
        let icon = tray(screen).icon.as_ref().expect("托盘缺少图标");
        let data = icon.data.as_ref().expect("托盘图标应为内嵌 SVG");
        assert_eq!(data.bytes(), foxui_nsh::LOGO_SVG.as_bytes());
    };
    assert_logo(app.screen());
    assert_visible(app, "label:FoxUI")?;
    for label in ["快译", "截图翻译", "划词翻译", "设置", "剪贴板监听", "退出"] {
        assert_ne!(menu(app.screen(), label).id, 0);
    }
    assert_eq!(menu(app.screen(), "剪贴板监听").checked, Some(false));
    tray_event(app, menu(app.screen(), "剪贴板监听").id);
    app.wait_until(
        "托盘显示剪贴板监听已启用",
        Duration::from_secs(2),
        |screen| menu(screen, "剪贴板监听").checked == Some(true),
    )?;
    assert_logo(app.screen());
    app.press_window_close("settings")?;
    app.wait_for_gone("id:tab-0", Duration::from_secs(1))?;
    assert!(app.window_ids()?.is_empty());
    assert!(!app.quit());
    tray_event(app, tray(app.screen()).click);
    app.wait_for("id:tab-0")?;
    tray_event(app, menu(app.screen(), "快译").id);
    app.wait_for("id:original")?;
    app.press_key("escape")?;
    app.wait_for_gone("id:original", Duration::from_secs(1))?;
    tray_event(app, menu(app.screen(), "截图翻译").id);
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    let mut windows = std::collections::BTreeSet::new();
    for (_, command) in app.screen().commands() {
        if let nsh_core::Command::Desktop(command) = command
            && let DesktopCommand::OpenWindow(open) = command.as_ref()
        {
            windows.insert(open.options.id.as_str());
            assert_eq!(
                open.options.attributes.taskbar,
                Some(open.options.id == "settings")
            );
            assert_eq!(open.options.attributes.frame, Some(WindowFrameStyle::None));
            assert_eq!(open.options.attributes.maximizable, Some(false));
            assert_eq!(open.options.attributes.shadow, Some(false));
        }
    }
    assert_eq!(
        windows,
        std::collections::BTreeSet::from([
            "quick_translate",
            "screenshot_translate",
            "screenshot_selector",
            "settings"
        ])
    );
    tray_event(app, menu(app.screen(), "退出").id);
    app.wait(Duration::from_millis(80))?;
    assert!(app.quit());
    Ok(())
}

#[test]
fn overlay_placeholder_keeps_crop() -> Test {
    let mut s = Session::start(configured(), ScreenshotOverlayTranslate)?;
    let app = &mut s.app;
    select(app)?;
    app.wait_for("请切换到提字翻译")?;
    assert!(!app.shows("二期"));
    assert!(!app.shows("id:copy-translation"));
    assert!(s.device.requests.lock().unwrap().is_empty());
    app.press("提字翻译")?;
    app.wait_for("zh-CN 译文 初次识别")?;
    assert_eq!(s.device.shots.load(Ordering::Relaxed), 1);
    assert_eq!(s.device.crops.lock().unwrap().len(), 1);
    Ok(())
}

#[test]
fn early_blur_is_rechecked_after_150_ms() -> Test {
    let clock = nsh_core::time::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
    let mut s = Session::launch(configured(), OpenSettings, Os::Windows, clock)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    app.pause_clock()?;
    tray_event(app, menu(app.screen(), "快译").id);
    app.wait_for("id:original")?;
    // The first rendered batch can arrive before the engine polls the
    // window's timeout task. Flush it while the manual clock is still paused.
    app.run_for(Duration::ZERO)?;
    assert!(app.window_state("quick_translate")?.unwrap().focused);
    tray_event(app, menu(app.screen(), "设置").id);
    app.run_for(Duration::ZERO)?;
    assert!(!app.window_state("quick_translate")?.unwrap().focused);
    assert!(app.window_state("settings")?.unwrap().focused);
    app.run_for(Duration::from_millis(149))?;
    assert!(app.window_state("quick_translate")?.is_some());
    app.run_for(Duration::from_millis(1))?;
    assert!(app.window_state("quick_translate")?.is_none());
    assert!(app.window_state("settings")?.is_some());
    Ok(())
}

#[test]
fn ocr_order_and_online_profiles() -> Test {
    let mut s = Session::start(configured(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-3")?;
    app.press("id:tab-3")?;
    app.press("label:OCR 配置")?;
    app.press("PaddleOCR ONNX")?;
    app.wait_for("使用 DirectML 加速")?;
    app.press("使用 DirectML 加速")?;
    app.press("启动时预加载模型")?;
    app.press("新增 HTTP 源")?;
    app.type_text("label:HTTP 端点", "https://example.invalid/ocr")?;
    app.type_text("id:api-key", "ocr-test-value")?;
    app.press("启用")?;
    app.press("加入回退链")?;
    app.press("id:up-http-1")?;
    app.press("新增视觉模型源")?;
    app.press("请求文字坐标")?;
    app.press("id:save")?;
    app.wait_for("已保存")?;
    let config = s.config();
    assert_eq!(config.ocr.fallback_chain, ["http-1", "paddle_ocr_onnx"]);
    use foxgloss_core::ocr::OcrProviderConfig::*;
    assert!(matches!(
        &config.ocr.profiles[1].provider,
        PaddleOcrOnnx {
            use_directml: true,
            preload: true,
            ..
        }
    ));
    let GenericHttp {
        secret_ref: Some(reference),
        ..
    } = &config.ocr.profiles[2].provider
    else {
        panic!("HTTP 源缺少密钥引用")
    };
    assert_eq!(s.device.secrets.get(reference).unwrap(), "ocr-test-value");
    assert!(
        !std::fs::read_to_string(s.dir.path().join("config.json"))
            .unwrap()
            .contains("ocr-test-value")
    );
    assert!(matches!(
        &config.ocr.profiles[3].provider,
        VisionLlm {
            request_bbox_json: true,
            ..
        }
    ));
    Ok(())
}

#[test]
fn websocket_and_draft_survive_theme_switch() -> Test {
    use foxgloss_core::{reasoning::ReasoningWireStyle, transport::*};
    let mut s = Session::start(configured(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.press("id:tab-1")?;
    app.press("label:传输模式")?;
    app.press("仅 WebSocket")?;
    app.press("label:WebSocket 预设")?;
    app.press("通用 JSON")?;
    app.press("label:HTTP 版本")?;
    app.press("强制 HTTP/1.1")?;
    app.press("label:推理参数格式")?;
    app.press("自定义 JSON")?;
    app.clear("label:开启推理时的 JSON")?;
    app.type_text("label:开启推理时的 JSON", r#"{"think":true}"#)?;
    app.type_text("label:模型 ID", "-draft")?;
    app.press("id:tab-0")?;
    app.press("Koro")?;
    app.press("无边框")?;
    app.press("id:theme")?;
    app.press("id:tab-1")?;
    assert_eq!(
        app.screen().input_text("label:模型 ID")?,
        Some("model-draft")
    );
    app.press_key("ctrl+s")?;
    app.wait_for("已保存")?;
    let m = &s.config().model_profiles[0];
    assert_eq!(m.transport.mode, TransportMode::WebSocketOnly);
    assert_eq!(
        m.transport.http_compat.version,
        HttpVersionPolicy::ForceHttp1_1
    );
    assert!(matches!(
        m.transport.ws.as_ref().unwrap().protocol_preset,
        WsProtocolPreset::GenericJson { .. }
    ));
    assert!(
        matches!(&m.reasoning.wire_style,ReasoningWireStyle::CustomPatch{enabled_patch,..} if enabled_patch["think"]==true)
    );
    Ok(())
}

#[test]
fn settings_sider_collapse_and_expand() -> Test {
    let mut s = Session::start(chinese_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    app.set_viewport(size(px(760.), px(560.)))?;
    app.wait(Duration::from_millis(300))?;
    assert_visible(app, "label:收起侧栏")?;
    let expanded_width = app.screen().layout("id:tab-0")?.unwrap().bounds.size.width;
    app.press("label:收起侧栏")?;
    app.wait_for("label:展开侧栏")?;
    app.wait(Duration::from_millis(320))?;
    let collapsed_width = app.screen().layout("id:tab-0")?.unwrap().bounds.size.width;
    assert!(
        collapsed_width < expanded_width,
        "expected collapsed width {collapsed_width:?} < expanded width {expanded_width:?}"
    );
    app.press("id:tab-4")?;
    app.wait_for("组件与依赖许可")?;
    assert_eq!(app.screen().count("label:FoxUI")?, 2);
    assert!(!app.shows("id:save"));
    app.press("label:展开侧栏")?;
    app.wait_for("label:收起侧栏")?;
    app.wait(Duration::from_millis(320))?;
    let restored_width = app.screen().layout("id:tab-0")?.unwrap().bounds.size.width;
    assert!(
        restored_width > collapsed_width,
        "expected restored width {restored_width:?} > collapsed width {collapsed_width:?}"
    );
    Ok(())
}

#[test]
fn settings_grid_reflows_without_losing_the_draft() -> Test {
    let mut s = Session::start(configured(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-0")?;
    app.set_environment("reduce motion", |env| env.reduce_motion = true)?;
    app.set_viewport(size(px(680.), px(480.)))?;
    for id in ["label:FoxUI", "label:关闭", "id:theme", "label:收起侧栏"] {
        assert_visible(app, id)?;
    }
    app.press("id:tab-1")?;
    app.wait_for("label:WebSocket 端点")?;
    let endpoint = "label:WebSocket 端点";
    let preset = "label:WebSocket 预设";
    app.type_text(endpoint, "/draft")?;
    let narrow = app.screen().layout(endpoint)?.unwrap().bounds;
    assert!(narrow.origin.y < app.screen().layout(preset)?.unwrap().bounds.origin.y);
    app.set_viewport(size(px(940.), px(560.)))?;
    app.wait_until(
        "WebSocket 配置切换到双列",
        Duration::from_secs(2),
        |screen| {
            let y = |label| screen.layout(label).unwrap().unwrap().bounds.origin.y;
            y(endpoint) == y(preset)
        },
    )?;
    assert_eq!(
        app.screen().input_text(endpoint)?,
        Some("wss://example.invalid/draft")
    );
    assert_visible(app, "id:save")?;
    app.press("label:关闭")?;
    app.wait_for_gone("id:tab-0", Duration::from_secs(1))
}

#[test]
fn quick_actions_fit_the_minimum_window() -> Test {
    let mut s = Session::start(configured(), QuickInputTranslate)?;
    let app = &mut s.app;
    app.wait_for("id:original")?;
    app.set_viewport(size(px(392.), px(235.)))?;
    for id in [
        "id:original",
        "label:翻译 Agent",
        "id:pin",
        "label:重新翻译",
        "label:关闭",
        "id:copy-translation",
        "label:目标语言",
        "推理重译",
    ] {
        assert_visible(app, id)?;
    }
    app.type_text("id:original", "draft")?;
    app.submit("id:original")?;
    app.wait_for("zh-CN 译文 draft")?;
    assert_visible(app, "id:translation")
}

fn english_config() -> AppConfig {
    let mut config = configured();
    config.ui_language = UiLanguage::En;
    config.model_profiles[0].name = "Test model".into();
    config.agent_profiles[0].name = "My agent".into();
    config.agent_profiles[0].prompt_template = "Translate".into();
    config
}

// These fixtures use English names and prompts. Never apply this check to user-provided text.
fn assert_english(app: &Headless) {
    let missed: Vec<_> = app
        .screen()
        .texts()
        .into_iter()
        .filter(|s| s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)))
        .collect();
    assert!(missed.is_empty(), "Untranslated interface text: {missed:?}");
}

#[test]
fn english_shortcuts_and_tray_follow_the_selected_language() -> Test {
    let mut s = Session::start_on(english_config(), OpenSettings, Os::Linux)?;
    let app = &mut s.app;
    app.wait_for("General and shortcuts")?;
    for label in [
        "FoxGloss Settings",
        "Interface language",
        "Global shortcuts",
        "Selection translation",
        "Settings",
        "Unassigned",
        "label:Close",
        "label:Collapse sidebar",
        "label:Clear Settings",
    ] {
        assert!(
            app.screen().count(label)? > 0,
            "{label} {:?}",
            app.screen().texts()
        );
    }
    assert_english(app);
    for label in [
        "Quick translate",
        "Screenshot translation",
        "Selection translation",
        "Settings",
        "Clipboard watch",
        "Quit",
    ] {
        assert_ne!(menu(app.screen(), label).id, 0);
    }
    app.press("label:Record Selection translation")?;
    app.wait_for("Press a shortcut")?;
    send_recorded_shortcut(app, "alt+w")?;
    app.wait_for("Alt+W is already assigned.")?;
    assert_english(app);
    app.press("label:Interface language")?;
    app.press("Simplified Chinese")?;
    app.wait_for("全局快捷键")?;
    assert!(app.shows("未绑定"));
    assert!(app.shows("Alt+W 已重复绑定"));
    assert_eq!(app.screen().count("label:收起侧栏")?, 1);
    assert_ne!(menu(app.screen(), "设置").id, 0);
    app.press("label:界面语言")?;
    app.press("English")?;
    app.wait_for("Global shortcuts")?;
    assert_english(app);
    assert_eq!(s.config().ui_language, UiLanguage::En);
    Ok(())
}

#[test]
fn english_settings_cover_models_agents_ocr_and_licenses() -> Test {
    let mut s = Session::start(english_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.press("id:tab-1")?;
    app.wait_for("WebSocket configuration")?;
    assert!(app.shows("Fall back to HTTP/1.1 if HTTP/2 fails"));
    assert!(app.shows("Configuration ID   m"));
    assert_english(app);
    app.press("label:WebSocket preset")?;
    app.press("Generic JSON")?;
    app.wait_for("Translation path")?;
    assert_english(app);
    app.press("Add model")?;
    app.wait_for("New model")?;
    app.press("id:save")?;
    app.wait_for("Enter a model ID for “New model”.")?;
    assert_english(app);
    app.press("id:tab-2")?;
    app.press("Add agent")?;
    app.wait_for("New agent")?;
    app.press("Add term")?;
    assert_eq!(app.screen().count("label:Bind model")?, 1);
    assert_eq!(app.screen().count("text:Reasoning override")?, 1);
    assert_english(app);
    app.press("id:tab-3")?;
    app.wait_for("Default source")?;
    app.press("label:OCR configuration")?;
    app.press("PaddleOCR ONNX")?;
    app.wait_for("Install PP-OCRv5")?;
    assert_english(app);
    app.press("Add HTTP source")?;
    app.wait_for("Text JSONPath")?;
    app.press("label:Request format")?;
    app.press("Multipart form")?;
    assert_english(app);
    app.press("Add vision model source")?;
    app.wait_for("label:Bind model")?;
    assert_english(app);
    app.press("id:tab-4")?;
    app.wait_for("Component and dependency licenses")?;
    app.wait_for("text:https://license.foxdenlab.dev/en/licenses/lgpl3-oc-1.0/")?;
    assert_english(app);
    Ok(())
}

#[test]
fn settings_fit_after_resizing_collapsing_and_changing_language() -> Test {
    let mut s = Session::start(english_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.set_environment("reduce motion", |env| env.reduce_motion = true)?;
    app.press("id:tab-1")?;
    app.type_text("label:Model ID", "-draft")?;
    for width in [680., 760., 940.] {
        app.set_viewport(size(px(width), px(560.)))?;
        app.wait(Duration::from_millis(100))?;
        assert_sidebar_fits(app)?;
        for caption in [
            "Fetch models",
            "Save and test connection",
            "Save settings",
            "Fall back to HTTP/1.1 if HTTP/2 fails",
        ] {
            assert_text_fits(app, caption);
        }
        assert_row_fits(app, width, &["label:Configuration name", "label:Provider"])?;
        assert_row_fits(app, width, &["label:Model ID", "id:api-key"])?;
        assert_row_fits(app, width, &["id:fetch-models", "id:test-connection"])?;
        assert_row_fits(app, width, &["id:settings-status", "id:save"])?;
    }
    let (_, en_end) = horizontal_bounds(app, "id:tab-0")?;
    app.press("label:Collapse sidebar")?;
    app.wait_for("label:Expand sidebar")?;
    app.wait(Duration::from_millis(300))?;
    assert!(horizontal_bounds(app, "id:tab-0")?.1 < en_end);
    app.press("label:Expand sidebar")?;
    app.press("id:tab-0")?;
    app.press("label:Interface language")?;
    app.press("Simplified Chinese")?;
    app.wait_for("全局快捷键")?;
    app.wait(Duration::from_millis(300))?;
    assert_sidebar_fits(app)?;
    assert!(horizontal_bounds(app, "id:tab-0")?.1 < en_end);
    app.press("id:tab-1")?;
    assert_eq!(
        app.screen().input_text("label:模型 ID")?,
        Some("model-draft")
    );
    Ok(())
}

#[test]
fn enlarged_english_navigation_and_model_actions_stay_inside_the_window() -> Test {
    let mut session = Session::start(english_config(), OpenSettings)?;
    let app = &mut session.app;
    app.wait_for("id:tab-0")?;
    app.set_viewport(size(px(680.), px(480.)))?;
    app.set_environment("enlarged text and display scaling", |env| {
        env.reduce_motion = true;
        env.pixel_ratio = 1.5;
        env.font_scale = 1.25;
    })?;
    app.wait(Duration::from_millis(240))?;
    for caption in [
        "Follow system",
        "Borderless",
        "Glacier",
        "English",
        "Selection translation",
    ] {
        assert_text_fits(app, caption);
    }
    for i in 0..5 {
        let tab = app.screen().layout(&format!("id:tab-{i}"))?.unwrap().bounds;
        let title = app
            .screen()
            .layout(&format!("id:tab-label-{i}"))?
            .unwrap()
            .bounds;
        assert!(
            title.origin.x.0 + title.size.width.0 <= tab.origin.x.0 + tab.size.width.0 + 1.
                && title.size.height.0 <= tab.size.height.0 + 1.,
            "{title:?} in {tab:?}"
        );
    }
    app.press("id:tab-1")?;
    app.wait_for("id:fetch-models")?;
    assert_row_fits(app, 680., &["id:fetch-models", "id:test-connection"])?;
    for caption in [
        "Fetch models",
        "Save and test connection",
        "Vision input",
        "Save settings",
    ] {
        assert_text_fits(app, caption);
    }
    Ok(())
}

#[test]
fn russian_language_selectors_fit_small_windows() -> Test {
    let mut config = english_config();
    config.ui_language = UiLanguage::Ru;
    let mut settings = Session::start(config.clone(), OpenSettings)?;
    let app = &mut settings.app;
    app.wait_for("id:tab-0")?;
    for width in [760., 680.] {
        app.set_viewport(size(px(width), px(560.)))?;
        app.wait(Duration::from_millis(200))?;
        assert_text_fits(app, "Китайский (упрощённый)");
        assert_text_fits(app, "Переводить только по двойному Ctrl+C");
    }
    drop(settings);

    let mut quick = Session::start(config.clone(), QuickInputTranslate)?;
    let app = &mut quick.app;
    app.wait_for("id:original")?;
    for width in [480., 420., 392.] {
        app.set_viewport(size(px(width), px(280.)))?;
        app.wait(Duration::from_millis(200))?;
        assert_text_fits(app, "Китайский (упрощённый)");
        assert_row_fits(
            app,
            width,
            &[
                "id:copy-translation",
                "label:Язык перевода",
                "id:reasoning-toggle",
            ],
        )?;
    }
    app.type_text("id:original", "draft")?;
    app.press("id:reasoning-toggle")?;
    app.wait_for("zh-CN 译文 draft")?;
    drop(quick);

    config.target_lang = "zh-TW".into();
    let mut photo = Session::start(config, ScreenshotTextTranslate)?;
    let app = &mut photo.app;
    select(app)?;
    app.wait_for("zh-TW 译文 初次识别")?;
    for width in [820., 680., 640., 540., 510.] {
        app.set_viewport(size(px(width), px(380.)))?;
        app.wait(Duration::from_millis(200))?;
        assert_text_fits(app, "Китайский (традиционный)");
        let title = if app.screen().count("text:Наложение на снимок")? > 0 {
            "Наложение на снимок"
        } else {
            "Наложение"
        };
        let (start, end) = horizontal_bounds(app, "id:overlay-mode")?;
        let (left, right) = horizontal_bounds(app, &format!("text:{title}"))?;
        assert!(
            left >= start && right <= end,
            "{title} spans {left}..{right} outside {start}..{end}"
        );
        assert_row_fits(
            app,
            width,
            &[
                "id:overlay-mode",
                "label:Источник OCR",
                "id:pin",
                "label:Новый снимок",
                "label:Закрыть",
            ],
        )?;
        assert_row_fits(
            app,
            width,
            &[
                "id:copy-translation",
                "id:copy-source",
                "label:Агент перевода",
                "label:Язык перевода",
                "id:retranslate",
            ],
        )?;
        let (left, right) = horizontal_bounds(app, "label:Агент перевода")?;
        assert!(
            right - left >= 80.,
            "Agent picker spans {left}..{right} at {width}"
        );
    }
    *photo.device.clipboard.lock().unwrap() = String::new();
    app.press("id:copy-source")?;
    assert_eq!(*photo.device.clipboard.lock().unwrap(), "初次识别");
    Ok(())
}

#[test]
fn english_translation_toolbars_fit_and_edit_menu_is_localized() -> Test {
    let mut s = Session::start(english_config(), QuickInputTranslate)?;
    let app = &mut s.app;
    app.wait_for("id:original")?;
    app.set_viewport(size(px(392.), px(235.)))?;
    app.wait(Duration::from_millis(240))?;
    assert_row_fits(
        app,
        392.,
        &[
            "label:Translation agent",
            "id:pin",
            "label:Translate again",
            "label:Close",
        ],
    )?;
    assert_row_fits(
        app,
        392.,
        &[
            "id:copy-translation",
            "label:Target language",
            "id:reasoning-toggle",
        ],
    )?;
    for width in [392., 420., 452., 468., 470., 480.] {
        app.set_viewport(size(px(width), px(280.)))?;
        app.wait(Duration::from_millis(90))?;
        assert_text_fits(app, "Reasoning");
        assert_text_fits(app, "Simplified Chinese");
        assert_row_fits(
            app,
            width,
            &[
                "id:copy-translation",
                "label:Target language",
                "id:reasoning-toggle",
            ],
        )?;
    }
    app.type_text("id:original", "draft")?;
    app.right_click("id:original")?;
    app.wait_for("id:field-edit-menu")?;
    app.wait_for("Select all")?;
    assert_english(app);
    app.press("Select all")?;
    app.wait_for_gone("id:field-edit-menu", Duration::from_secs(1))?;
    drop(s);

    let mut s = Session::start(english_config(), ScreenshotTextTranslate)?;
    let app = &mut s.app;
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    for width in [510., 540., 560., 610., 680., 720., 820.] {
        app.set_viewport(size(px(width), px(380.)))?;
        app.wait(Duration::from_millis(210))?;
        assert_row_fits(
            app,
            width,
            &[
                "id:overlay-mode",
                "label:OCR source",
                "id:pin",
                "label:Capture again",
                "label:Close",
            ],
        )?;
        assert_row_fits(
            app,
            width,
            &[
                "id:copy-translation",
                "id:copy-source",
                "label:Translation agent",
                "label:Target language",
                "id:retranslate",
            ],
        )?;
        let (left, right) = horizontal_bounds(app, "label:Translation agent")?;
        assert!(
            right - left >= 80.,
            "Agent picker spans {left}..{right} at {width}"
        );
    }
    let agent = horizontal_bounds(app, "label:Translation agent")?;
    app.press("id:copy-translation")?;
    app.wait_for("Copied")?;
    assert_eq!(horizontal_bounds(app, "label:Translation agent")?, agent);
    Ok(())
}

#[test]
fn english_failure_messages_fit_beside_save_and_follow_language_changes() -> Test {
    let mut s = Session::start(english_config(), OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-1")?;
    app.set_viewport(size(px(680.), px(480.)))?;
    app.press("id:tab-1")?;
    app.type_text("label:HTTP endpoint", "invalid")?;
    app.press("id:fetch-models")?;
    app.wait_for("Fetching failed. Invalid configuration. Enter a valid HTTP endpoint.")?;
    assert_english(app);
    assert_row_fits(app, 680., &["id:settings-status", "id:save"])?;
    *s.device.probe_failure.lock().unwrap() = Some(LlmError::Timeout("首字节"));
    app.press("id:test-connection")?;
    app.wait_for("Saved. Connection failed. Timed out waiting for the first byte.")?;
    assert_english(app);
    assert_row_fits(app, 680., &["id:settings-status", "id:save"])?;
    app.press("label:Close")?;
    s.keys.send(QuickInputTranslate).unwrap();
    app.wait_for("id:original")?;
    app.press("id:pin")?;
    *s.device.next_reply.lock().unwrap() = Some(Err(LlmError::HttpStatus(429)));
    app.type_text("id:original", "test")?;
    app.submit("id:original")?;
    app.wait_for("HTTP request failed with status 429.")?;
    assert_english(app);
    s.keys.send(OpenSettings).unwrap();
    app.wait_for("label:Interface language")?;
    app.press("label:Interface language")?;
    app.press("Simplified Chinese")?;
    app.wait_for("HTTP 请求失败，状态码 429")?;
    Ok(())
}

#[test]
fn paddle_performance_edits_are_per_source_and_reset_without_changing_the_device() -> Test {
    use foxgloss_core::ocr::{OcrProviderConfig, PaddlePerformance};
    let mut config = configured();
    config.theme.appearance = ThemeAppearance::Dark;
    config.ocr.profiles.swap(0, 1);
    let mut extra = config.ocr.profiles[0].clone();
    extra.id = "paddle-2".into();
    extra.name = "Other Paddle".into();
    config.ocr.profiles.push(extra.clone());
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-3")?;
    app.press("id:tab-3")?;
    app.wait_for("id:paddle-preset-balanced")?;
    assert!(!app.shows("自定义"));
    assert!(!app.shows("每批文字框数"));
    app.press("id:paddle-preset-high")?;
    app.wait_until("high performance summary", Duration::from_secs(2), |screen| {
        screen
            .texts()
            .into_iter()
            .any(|t| t.contains("按当前设备配置（") && t.contains("常驻内存"))
    })?;
    app.press("id:paddle-preset-low")?;
    app.wait_for("减小批量并更快释放模型，适合内存或显存紧张的设备。")?;
    app.press("id:paddle-advanced-toggle")?;
    app.wait_for("30 秒")?;
    assert!(!app.screen().enabled("id:paddle-arena")?);
    app.press("id:paddle-preset-balanced")?;
    app.wait_for("自动（4）")?;
    app.wait_for("2 分钟")?;
    assert!(!app.screen().enabled("id:paddle-arena")?);
    app.press("使用 DirectML 加速")?;
    app.wait_for("自动（8）")?;
    app.wait_for("自动（2）")?;
    app.press("id:paddle-preload")?;
    app.press("id:paddle-arena")?;
    app.press("label:每批文字框数")?;
    app.press("4")?;
    app.wait_for("id:paddle-custom-badge")?;
    app.press("label:ONNX 线程数")?;
    app.press("6")?;
    app.press("label:空闲后释放模型")?;
    app.press("从不释放")?;
    app.press("使用 DirectML 加速")?;
    assert!(!app.screen().enabled("id:paddle-arena")?);
    app.press("使用 DirectML 加速")?;
    app.press("label:OCR 配置")?;
    app.press("Other Paddle")?;
    app.wait_for("兼顾识别速度与资源占用，空闲 2 分钟后释放模型。")?;
    assert!(!app.shows("每批文字框数"));
    app.press("label:OCR 配置")?;
    app.press("PaddleOCR ONNX")?;
    app.wait_for("id:paddle-custom-badge")?;
    app.press("id:paddle-advanced-toggle")?;
    app.wait_for("从不释放")?;
    assert!(s.device.preloads.lock().unwrap().is_empty());
    app.press_key("ctrl+s")?;
    app.wait_for("模型已预加载")?;
    let saved = AppConfig::load(s.dir.path().join("config.json")).unwrap();
    assert_eq!(saved.ocr.profiles[2], extra);
    let OcrProviderConfig::PaddleOcrOnnx {
        use_directml: true,
        preload: true,
        performance,
        ..
    } = saved.ocr.profiles[0].provider
    else {
        panic!("missing saved settings")
    };
    assert_eq!(
        performance,
        PaddlePerformance {
            threads: Some(6),
            region_batch_size: Some(4),
            directml_memory_arena: false,
            idle_timeout_secs: 0,
        }
    );
    app.press("id:paddle-preset-balanced")?;
    app.wait_for("自动（8）")?;
    app.wait_for("自动（2）")?;
    app.wait_for("2 分钟")?;
    assert!(!app.shows("自定义"));
    assert!(!app.shows("模型已预加载"));
    app.press("id:save")?;
    app.wait_for("模型已预加载")?;
    let saved = s.config();
    assert!(matches!(&saved.ocr.profiles[0].provider,
        OcrProviderConfig::PaddleOcrOnnx { model_dir, use_directml:true, preload:true, performance }
            if model_dir == "models/pp-ocrv5" && *performance == PaddlePerformance::default()
    ));
    Ok(())
}

#[test]
fn paddle_keyboard_selects_a_timeout_and_returns_to_automatic_batching() -> Test {
    let mut config = configured();
    config.ocr.profiles.swap(0, 1);
    config.theme.appearance = ThemeAppearance::Light;
    config.theme.reduce_motion = true;
    let mut s = Session::start_on(config, OpenSettings, Os::Linux)?;
    let app = &mut s.app;
    app.wait_for("id:tab-3")?;
    app.press("id:tab-3")?;
    app.press("id:paddle-advanced-toggle")?;
    app.press("label:每批文字框数")?;
    app.press_key("end")?;
    app.press_key("enter")?;
    app.wait_for("64")?;
    app.press("label:每批文字框数")?;
    app.press_key("home")?;
    app.press_key("enter")?;
    app.wait_for("自动（4）")?;
    app.press("label:空闲后释放模型")?;
    app.press_key("home")?;
    app.press_key("down")?;
    app.press_key("enter")?;
    app.wait_for("30 秒")?;
    app.press_key("ctrl+s")?;
    app.wait_for("已保存")?;
    let saved = s.config();
    let foxgloss_core::ocr::OcrProviderConfig::PaddleOcrOnnx { performance, .. } =
        saved.ocr.profiles[0].provider
    else {
        panic!("missing Paddle profile")
    };
    assert_eq!(performance.idle_timeout_secs, 30);
    assert_eq!(performance.region_batch_size, None);
    Ok(())
}

#[test]
fn paddle_residency_follows_reloads_and_ignores_the_previous_registry() -> Test {
    use foxgloss_core::ocr::OcrProviderConfig;
    let mut config = configured();
    config.ocr.profiles.swap(0, 1);
    let OcrProviderConfig::PaddleOcrOnnx { performance, .. } = &mut config.ocr.profiles[0].provider
    else {
        panic!("missing PaddleOCR profile")
    };
    performance.threads = Some(3);
    performance.idle_timeout_secs = 75;
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-3")?;
    app.press("id:tab-3")?;
    app.wait_for("id:paddle-custom-badge")?;
    app.press("id:paddle-advanced-toggle")?;
    app.wait_for("3")?;
    app.wait_for("75 秒")?;
    let state = || s.device.model_state.lock().unwrap().clone().unwrap();
    let old = state();
    old.send_replace(true);
    app.wait_for("模型已加载")?;
    let released = "空闲模型已释放，下次识别时重新加载。";
    old.send_replace(false);
    app.wait_for(released)?;
    app.press("id:paddle-preload")?;
    app.press("id:save")?;
    app.wait_for("模型已预加载")?;
    let current = state();
    old.send_replace(true);
    old.send_replace(false);
    app.wait_until(
        "previous subscription closed",
        Duration::from_secs(2),
        |_| old.receiver_count() == 0,
    )?;
    assert!(app.shows("模型已预加载"));
    assert_eq!(old.receiver_count(), 0);
    current.send_replace(false);
    app.wait_for(released)?;
    current.send_replace(true);
    app.wait_for("模型已加载")?;
    assert_eq!(s.device.preloads.lock().unwrap().len(), 1);
    Ok(())
}

#[test]
fn paddle_preload_respects_saved_settings_and_skips_disabled_sources() -> Test {
    use foxgloss_core::ocr::{OcrProviderConfig, OcrUnavailableReason};
    let mut config = configured();
    let mut disabled = config.ocr.profiles[1].clone();
    disabled.id = "disabled".into();
    disabled.name = "Disabled".into();
    disabled.enabled = false;
    let OcrProviderConfig::PaddleOcrOnnx { preload, .. } = &mut disabled.provider else {
        panic!("missing PaddleOCR profile")
    };
    *preload = true;
    config.ocr.profiles.push(disabled);
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-3")?;
    app.press("id:tab-3")?;
    app.press("label:OCR 配置")?;
    app.press("PaddleOCR ONNX")?;
    app.press("id:paddle-preload")?;
    assert!(s.device.preloads.lock().unwrap().is_empty());
    *s.device.preload_failure.lock().unwrap() =
        Some(OcrUnavailableReason::MissingModel("test.onnx".into()).into());
    app.press("id:save")?;
    app.wait_for("预加载失败，未找到 OCR 模型 test.onnx")?;
    app.press("使用 DirectML 加速")?;
    assert!(!app.shows("预加载失败，未找到 OCR 模型 test.onnx"));
    assert_eq!(s.device.preloads.lock().unwrap().len(), 1);
    app.press("id:save")?;
    app.wait_for("模型已预加载")?;
    app.press("id:tab-1")?;
    app.type_text("label:模型 ID", "-new")?;
    app.press("id:save")?;
    app.wait_for("已保存")?;
    app.press("id:tab-3")?;
    app.wait_for("模型已预加载")?;
    app.press("id:paddle-preload")?;
    app.press("id:save")?;
    app.wait_for("已保存")?;
    app.press("id:paddle-preload")?;
    assert!(!app.shows("模型已预加载"));
    assert_eq!(
        *s.device.preloads.lock().unwrap(),
        ["paddle_ocr_onnx", "paddle_ocr_onnx"]
    );
    assert!(matches!(
        s.config().ocr.profiles[1].provider,
        OcrProviderConfig::PaddleOcrOnnx { preload: false, .. }
    ));
    Ok(())
}

#[test]
fn paddle_preload_controls_fit_all_languages_at_minimum_width() -> Test {
    use foxgloss_core::ocr::OcrProviderConfig;
    for (lang, caption, ready) in [
        (UiLanguage::ZhCn, "启动时预加载模型", "模型已预加载"),
        (
            UiLanguage::En,
            "Preload models at startup",
            "Models preloaded",
        ),
        (
            UiLanguage::Ja,
            "起動時にモデルを読み込む",
            "モデルの読み込み完了",
        ),
        (
            UiLanguage::Ko,
            "시작할 때 모델 미리 로드",
            "모델 미리 로드 완료",
        ),
        (
            UiLanguage::KoKp,
            "기동할 때 모형을 미리 적재",
            "모형 사전적재 완료",
        ),
        (
            UiLanguage::Ru,
            "Загружать модели при запуске",
            "Модели загружены",
        ),
    ] {
        let mut config = configured();
        config.ui_language = lang;
        config.theme.reduce_motion = true;
        config.ocr.profiles.swap(0, 1);
        let OcrProviderConfig::PaddleOcrOnnx { preload, .. } = &mut config.ocr.profiles[0].provider
        else {
            panic!("missing PaddleOCR profile")
        };
        *preload = true;
        let mut s = Session::start(config, OpenSettings)?;
        let app = &mut s.app;
        app.wait_for("id:tab-3")?;
        app.set_viewport(size(px(680.), px(480.)))?;
        app.press("id:tab-3")?;
        app.wait_for(ready)?;
        assert_text_fits(app, caption);
        assert_text_fits(app, ready);
        let labels = match lang {
            UiLanguage::ZhCn => [
                "性能与内存",
                "高性能",
                "平衡",
                "低显存",
                "高级设置",
                "每批文字框数",
                "ONNX 线程数",
                "空闲后释放模型",
                "复用 DirectML 显存缓冲池",
            ],
            UiLanguage::En => [
                "Performance and memory",
                "Performance",
                "Balanced",
                "Low memory",
                "Advanced settings",
                "Text boxes per batch",
                "ONNX threads",
                "Unload when idle",
                "Reuse DirectML GPU buffers",
            ],
            UiLanguage::Ja => [
                "パフォーマンスとメモリ",
                "高速",
                "バランス",
                "低メモリ",
                "詳細設定",
                "バッチ内の文字領域数",
                "ONNX スレッド数",
                "待機時のモデル解放",
                "DirectML の GPU バッファーを再利用",
            ],
            UiLanguage::Ko => [
                "성능 및 메모리",
                "고성능",
                "균형",
                "저메모리",
                "고급 설정",
                "배치당 텍스트 영역 수",
                "ONNX 스레드 수",
                "유휴 시 모델 해제",
                "DirectML GPU 버퍼 재사용",
            ],
            UiLanguage::KoKp => [
                "성능과 기억기",
                "고성능",
                "균형",
                "저기억기",
                "고급설정",
                "회당 문자구역수",
                "ONNX 실줄기수",
                "유휴시 모형 해제",
                "DirectML GPU 완충기 재리용",
            ],
            UiLanguage::Ru => [
                "Скорость и память",
                "Скорость",
                "Баланс",
                "Мало памяти",
                "Дополнительно",
                "Блоков в пакете",
                "Потоки ONNX",
                "Выгрузка при простое",
                "Повторно использовать буферы DirectML",
            ],
            UiLanguage::System => unreachable!(),
        };
        for label in &labels[..5] {
            assert_text_fits(app, label);
        }
        assert!(!app.shows(labels[5]));
        app.press("id:paddle-advanced-toggle")?;
        app.wait_for(labels[5])?;
        for label in &labels[5..] {
            assert_text_fits(app, label);
        }
        let bounds = |name: &str| {
            app.screen()
                .layout(&format!("label:{name}"))
                .unwrap()
                .unwrap()
                .bounds
        };
        let batch = bounds(labels[5]);
        let threads = bounds(labels[6]);
        let idle = bounds(labels[7]);
        assert_eq!(batch.origin.y, threads.origin.y);
        assert!(idle.origin.y > threads.origin.y);
        assert!(batch.origin.x + batch.size.width <= threads.origin.x);
        assert!(idle.origin.x + idle.size.width <= px(680.));
        app.set_viewport(size(px(1120.), px(800.)))?;
        let wide = |name: &str| {
            app.screen()
                .layout(&format!("label:{name}"))
                .unwrap()
                .unwrap()
                .bounds
        };
        assert_eq!(wide(labels[5]).origin.y, wide(labels[7]).origin.y);
        assert_eq!(*s.device.preloads.lock().unwrap(), ["paddle_ocr_onnx"]);
    }
    Ok(())
}

#[test]
#[cfg(all(windows, target_arch = "x86_64"))]
fn paddle_installation_status_survives_page_changes_and_refreshes_files() -> Test {
    use foxgloss_core::ocr::OcrProviderConfig;
    use foxgloss_ocr::{PADDLE_BUNDLED, PADDLE_MODEL_FILES};
    let dir = tempfile::tempdir().unwrap();
    let mut config = english_config();
    let source = config
        .ocr
        .profiles
        .iter_mut()
        .find(|p| matches!(p.provider, OcrProviderConfig::PaddleOcrOnnx { .. }))
        .unwrap();
    source.provider = OcrProviderConfig::PaddleOcrOnnx {
        model_dir: dir.path().display().to_string(),
        use_directml: false,
        preload: true,
        performance: Default::default(),
    };
    // Even a non-bundled build fails locally before it can download anything.
    let existing = dir.path().join(PADDLE_MODEL_FILES[0]);
    std::fs::write(&existing, b"keep me").unwrap();
    let mut s = Session::start(config, OpenSettings)?;
    let app = &mut s.app;
    app.wait_for("id:tab-3")?;
    app.set_viewport(size(px(680.), px(480.)))?;
    app.press("id:tab-3")?;
    app.press("label:OCR configuration")?;
    app.press("PaddleOCR ONNX")?;
    app.wait_for("Models preloaded")?;
    app.press("id:install-paddle")?;
    app.wait_for(&format!("Verification failed for {}. The original file was kept. Choose another folder or move the file.", PADDLE_MODEL_FILES[0]))?;
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep me");
    assert_eq!(s.device.preloads.lock().unwrap().len(), 1);
    assert_english(app);
    if !PADDLE_BUNDLED {
        return Ok(());
    }
    std::fs::remove_file(existing).unwrap();
    app.press("id:install-paddle")?;
    app.press("id:tab-2")?;
    app.wait_for("Agent name")?;
    app.press("id:tab-3")?;
    app.wait_until("PP-OCRv5 installed", Duration::from_secs(30), |screen| {
        screen.texts().contains(&"PP-OCRv5 installed")
    })?;
    app.wait_for(&format!(
        "Models and ONNX Runtime are ready · {}",
        dir.path().display()
    ))?;
    assert!(app.screen().enabled("id:install-paddle")?);
    app.wait_for("Models preloaded")?;
    assert_eq!(s.device.preloads.lock().unwrap().len(), 2);
    assert_english(app);
    Ok(())
}

#[test]
fn screenshot_merge_paragraphs_button_toggles_source_retranslates_and_persists() -> Test {
    assert!(AppConfig::default().merge_ocr_paragraphs);
    let mut s = Session::start(configured(), ScreenshotTextTranslate)?;
    select(&mut s.app)?;
    s.app.wait_for("zh-CN 译文 初次识别")?;
    assert_visible(&mut s.app, "id:merge-paragraphs")?;
    assert_text_fits(&mut s.app, "合并段落");
    s.app.press("id:merge-paragraphs")?;
    assert!(!s.config().merge_ocr_paragraphs);
    s.app.clear("id:original")?;
    s.app.type_text("id:original", "第一行保持一\n致。")?;
    s.app.press("id:merge-paragraphs")?;
    s.app.wait_for("zh-CN 译文 第一行保持一致。")?;
    assert_eq!(
        s.app.screen().input_text("id:original")?,
        Some("第一行保持一致。")
    );
    assert!(s.config().merge_ocr_paragraphs);
    s.app.press("id:merge-paragraphs")?;
    s.app.wait_for("zh-CN 译文 第一行保持一\n致。")?;
    assert_eq!(
        s.app.screen().input_text("id:original")?,
        Some("第一行保持一\n致。")
    );
    assert!(!s.config().merge_ocr_paragraphs);
    Ok(())
}

#[test]
fn settings_merge_paragraphs_toggle_defaults_on_and_persists() -> Test {
    let mut s = Session::start(configured(), OpenSettings)?;
    s.app.wait_for("id:setting-merge-paragraphs")?;
    s.app.press("id:setting-merge-paragraphs")?;
    assert!(!s.config().merge_ocr_paragraphs);
    s.app.press("id:setting-merge-paragraphs")?;
    assert!(s.config().merge_ocr_paragraphs);
    Ok(())
}

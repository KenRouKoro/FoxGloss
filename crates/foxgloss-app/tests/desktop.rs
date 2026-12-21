use async_trait::async_trait;
use foxgloss_app::{
    mount,
    services::{Engines, Recognizer, Services},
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
use nsh_testing::{Headless, TouchAction, TouchPointer};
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
    secrets: Arc<MemorySecretStore>,
    clipboard: Mutex<String>,
    copy: Mutex<Option<ClipboardEvent>>,
    requests: Mutex<Vec<(TranslationBatchRequest, CancellationToken)>>,
    crops: Mutex<Vec<(Option<String>, CaptureRegion, CancellationToken)>>,
    shots: AtomicUsize,
    warms: AtomicUsize,
    next_selection: Mutex<Option<SelectionOutcome>>,
    next_reply: Mutex<Option<Result<String, LlmError>>>,
    probe_failure: Mutex<Option<LlmError>>,
    keys: Mutex<KeybindingsConfig>,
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
            sink.send(event)
                .await
                .map_err(|_| LlmError::ReceiverClosed)?;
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
                    .enable_time()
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
    assert!(
        !layout.clipped && !layout.hidden && layout.bounds.size.height.0 > 0.,
        "{id} {layout:?}"
    );
    Ok(())
}

fn configured() -> AppConfig {
    let mut config = AppConfig::default();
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
    app.press("id:copy-translation")?;
    app.wait_for("已复制")?;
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
fn screenshot_uses_frozen_region_and_retranslates() -> Test {
    let mut s = Session::start(configured(), ScreenshotTextTranslate)?;
    let app = &mut s.app;
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    assert!(!app.screen().enabled("id:overlay-mode")?);
    for w in [540., 820.] {
        app.set_viewport(size(px(w), px(380.)))?;
        app.wait(Duration::from_millis(210))?;
        for id in [
            "id:original",
            "id:translation",
            "id:overlay-mode",
            "label:OCR 源",
            "label:翻译 Agent",
            "id:pin",
        ] {
            assert_visible(app, id)?;
        }
        let original = app.screen().layout("id:original")?.unwrap().bounds;
        let translation = app.screen().layout("id:translation")?.unwrap().bounds;
        if w < 720. {
            assert!(original.origin.y + original.size.height < translation.origin.y);
        } else {
            assert!(original.origin.x + original.size.width < translation.origin.x);
        }
    }
    app.press("label:OCR 源")?;
    app.press("PaddleOCR ONNX")?;
    app.wait_for("zh-CN 译文 再次识别")?;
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
    app.press_key("ctrl+enter")?;
    app.wait_for("zh-CN 译文 再次识别修订")?;
    app.press("复制原文")?;
    assert_eq!(*s.device.clipboard.lock().unwrap(), "再次识别修订");
    app.press_key("escape")?;
    app.wait_for_gone("id:original", Duration::from_secs(1))?;
    assert!(!app.quit());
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
    tray_event(app, menu(app, "划词翻译").id);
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
    let mut s = Session::start(AppConfig::default(), OpenSettings)?;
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
    app.type_text("label:HTTP 端点", "https://example.invalid")?;
    app.press("id:test-connection")?;
    app.wait_for("新模型 · ws · TTFT 43 ms")?;
    *s.device.probe_failure.lock().unwrap() = Some(LlmError::Timeout("首字节"));
    app.press("id:test-connection")?;
    app.wait_for("等待首字节超时")?;
    assert!(!app.shows("新模型 · ws · TTFT 43 ms"));
    app.press("id:tab-2")?;
    app.press("新增 Agent")?;
    app.press("添加术语")?;
    app.type_text("label:原词", "ink")?;
    app.type_text("label:译名", "墨水")?;
    app.press("id:save")?;
    app.press("id:tab-3")?;
    app.wait_for("Windows Media OCR 语言")?;
    app.press("id:tab-4")?;
    app.wait_for("Ionicons  ·  MIT")?;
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
    app.press_key("alt+w")?;
    app.wait_for("Alt+W 已重复绑定")?;
    assert_eq!(app.screen().count("Alt+W 已重复绑定")?, 2);
    app.press(record)?;
    app.press_key("alt+x")?;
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
    app.press_key("ctrl+shift+r")?;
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

fn tray(app: &Headless) -> &nsh_core::desktop::Tray {
    app.screen()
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

fn menu(app: &Headless, name: &str) -> nsh_core::desktop::MenuAction {
    tray(app)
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
    assert_eq!(tray(app).tooltip, "FoxGloss");
    assert!(tray(app).icon.is_some());
    for label in ["快译", "截图翻译", "划词翻译", "设置", "剪贴板监听", "退出"] {
        assert_ne!(menu(app, label).id, 0);
    }
    assert_eq!(menu(app, "剪贴板监听").checked, Some(false));
    tray_event(app, menu(app, "剪贴板监听").id);
    app.wait(Duration::from_millis(85))?;
    assert_eq!(menu(app, "剪贴板监听").checked, Some(true));
    app.press_window_close("settings")?;
    app.wait_for_gone("id:tab-0", Duration::from_secs(1))?;
    assert!(app.window_ids()?.is_empty());
    assert!(!app.quit());
    tray_event(app, tray(app).click);
    app.wait_for("id:tab-0")?;
    tray_event(app, menu(app, "快译").id);
    app.wait_for("id:original")?;
    app.press_key("escape")?;
    app.wait_for_gone("id:original", Duration::from_secs(1))?;
    tray_event(app, menu(app, "截图翻译").id);
    select(app)?;
    app.wait_for("zh-CN 译文 初次识别")?;
    let mut windows = std::collections::BTreeSet::new();
    for (_, command) in app.screen().commands() {
        if let nsh_core::Command::Desktop(command) = command
            && let DesktopCommand::OpenWindow(open) = command.as_ref()
        {
            windows.insert(open.options.id.as_str());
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
    tray_event(app, menu(app, "退出").id);
    app.wait(Duration::from_millis(80))?;
    assert!(app.quit());
    Ok(())
}

#[test]
fn overlay_placeholder_keeps_crop() -> Test {
    let mut s = Session::start(configured(), ScreenshotOverlayTranslate)?;
    let app = &mut s.app;
    select(app)?;
    app.wait_for("原图覆写尚未实现，请使用提字翻译")?;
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
    tray_event(app, menu(app, "快译").id);
    app.wait_for("id:original")?;
    assert!(app.window_state("quick_translate")?.unwrap().focused);
    tray_event(app, menu(app, "设置").id);
    app.run_for(Duration::from_millis(149))?;
    assert!(!app.window_state("quick_translate")?.unwrap().focused);
    assert!(app.window_state("settings")?.unwrap().focused);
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

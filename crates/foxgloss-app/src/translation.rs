use foxgloss_core::{
    config::{AppConfig, WindowKind},
    geometry::CaptureRegion,
    ocr::OcrDocument,
    reasoning::ReasoningMode,
    translation::{TranslationBatchRequest, TranslationEvent},
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

use crate::{AppStore, windows::Surface};
use foxgloss_overlay::{OverlayRenderer, PlaceholderOverlayRenderer, build_render_plan};
use nsh_core::prelude::*;
use tokio::sync::mpsc;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    Idle,
    Recognizing,
    Translating,
}

#[derive(Clone, Copy)]
pub(crate) struct Translation {
    pub surface: Surface,
    pub source: Signal<String>,
    pub output: Signal<String>,
    pub thoughts: Signal<String>,
    pub protocol: Signal<String>,
    pub status: Signal<String>,
    pub error: Signal<String>,
    pub stage: Signal<Stage>,
    pub agent: Signal<String>,
    pub language: Signal<String>,
    pub mode: Signal<Option<ReasoningMode>>,
    pub expanded: Signal<bool>,
    pub show_thoughts: Signal<bool>,
    pub copied: Signal<bool>,
    pub ocr_id: Signal<String>,
    pub capture: Stored<Option<Arc<CaptureRegion>>>,
    pub document: Stored<Option<OcrDocument>>,
    pub overlay: Signal<bool>,
    copy_serial: Stored<u64>,
}

impl Translation {
    pub fn new(kind: WindowKind) -> Self {
        Self {
            surface: Surface::new(kind),
            source: signal(String::new()),
            output: signal(String::new()),
            thoughts: signal(String::new()),
            protocol: signal(String::new()),
            status: signal(String::new()),
            error: signal(String::new()),
            stage: signal(Stage::Idle),
            agent: signal(String::new()),
            language: signal(String::new()),
            mode: signal(None),
            expanded: signal(false),
            show_thoughts: signal(false),
            copied: signal(false),
            ocr_id: signal(String::new()),
            capture: stored(None),
            document: stored(None),
            overlay: signal(false),
            copy_serial: stored(0),
        }
    }

    pub fn prepare(self, config: &AppConfig, source: String, edit: bool) {
        self.stop();
        self.reset();
        self.source.set(source);
        self.expanded.set(edit);
        self.agent.set(
            config
                .default_agent_profile_id
                .clone()
                .or_else(|| config.agent_profiles.first().map(|a| a.id.clone()))
                .unwrap_or_default(),
        );
        self.language.set(config.target_lang.clone());
        self.ocr_id.set(config.ocr.default_profile_id.clone());
        self.mode.set(None);
        self.overlay.set(false);
    }

    fn reset(self) {
        self.error.set(String::new());
        self.status.set(String::new());
        self.output.set(String::new());
        self.thoughts.set(String::new());
        self.protocol.set(String::new());
        self.show_thoughts.set(false);
        self.copied.set(false);
    }

    pub fn stop(self) {
        self.surface.task.get().cancel();
        self.stage.set(Stage::Idle);
        self.status.set("已停止".into());
    }

    pub fn reasoning(self, app: AppStore) -> (ReasoningMode, bool) {
        let id = self.agent.get();
        let mode = self.mode.get();
        app.config.with(|c| {
            let agent = c.agent_profiles.iter().find(|a| a.id == id);
            let model =
                agent.and_then(|a| c.model_profiles.iter().find(|m| m.id == a.model_profile_id));
            let effective = mode
                .or_else(|| agent.and_then(|a| a.reasoning_override))
                .or_else(|| model.map(|m| m.reasoning.mode))
                .unwrap_or(ReasoningMode::Inherit);
            (
                effective,
                effective == ReasoningMode::Enabled
                    && model.is_some_and(|m| m.reasoning.expose_reasoning_stream),
            )
        })
    }

    pub fn translate(self, app: AppStore) {
        if self.stage.get_untracked() == Stage::Recognizing || self.overlay.get_untracked() {
            return;
        }
        self.stop();
        self.reset();
        let text = self.source.get_untracked();
        if text.trim().is_empty() {
            self.expanded.set(true);
            self.status.set("输入原文后翻译".into());
            return;
        }
        let agent_id = self.agent.get_untracked();
        let Some(policy) = app.config.with_untracked(|c| {
            c.agent_profiles
                .iter()
                .find(|a| a.id == agent_id)
                .map(|a| a.batch_policy.clone())
        }) else {
            self.error.set("请先在设置中添加模型和翻译 Agent".into());
            return;
        };
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = format!("translate-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let mut request =
            TranslationBatchRequest::single(id, agent_id, text, self.language.get_untracked());
        request.batch_policy = policy;
        request.reasoning_override = self.mode.get_untracked();
        let expose = self.reasoning(app).1;
        self.stage.set(Stage::Translating);
        self.status.set("翻译中…".into());
        let token = self.surface.begin();
        let worker_token = token.clone();
        let engine = app.engines.with(|e| e.translator.clone());
        let (tx, mut rx) = mpsc::channel(64);
        let job = app.runtime().spawn(async move {
            engine
                .translate_batch_stream(request, tx, worker_token)
                .await
        });
        app.owner.run(move || {
            spawn(async move {
                while let Some(event) = rx.recv().await {
                    if token.is_cancelled() {
                        return;
                    }
                    use TranslationEvent::*;
                    match event {
                        Started { transport_used, .. } => {
                            self.protocol.set(match transport_used.as_str() {
                                "ws" => "WS".into(),
                                "http2_sse" => "H2".into(),
                                "http1_sse" => "H1".into(),
                                _ => transport_used,
                            })
                        }
                        ReasoningDelta { delta, .. } if expose => {
                            self.thoughts.update(|t| t.push_str(&delta))
                        }
                        ItemDelta { delta, .. } => {
                            self.status.set(String::new());
                            self.output.update(|t| t.push_str(&delta));
                            self.copied.set(false);
                        }
                        ItemFinished {
                            translated_text, ..
                        } => self.output.set(translated_text),
                        Error { message, .. } => self.error.set(message),
                        _ => {}
                    }
                }
                let result = job.await;
                if !token.is_cancelled() {
                    self.stage.set(Stage::Idle);
                    self.status.set(String::new());
                    match result {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => self.error.set(e.to_string()),
                        Err(e) => self.error.set(e.to_string()),
                    }
                }
            })
        });
    }

    pub fn recognize(self, app: AppStore, source: Option<String>) {
        let region = self.capture.get().expect("提字窗口需要选区");
        let token = self.surface.begin();
        self.reset();
        self.source.set(String::new());
        self.document.replace(None);
        self.stage.set(Stage::Recognizing);
        self.status.set("正在识别文字…".into());
        if let Some(id) = &source {
            self.ocr_id.set(id.clone());
        }
        let agent = self.agent.get_untracked();
        let warm = source.is_none()
            && !self.overlay.get_untracked()
            && app.config.with_untracked(|c| {
                c.agent_profiles
                    .iter()
                    .find(|a| a.id == agent)
                    .and_then(|a| c.model_profiles.iter().find(|m| m.id == a.model_profile_id))
                    .is_some_and(|m| {
                        m.transport.mode != foxgloss_core::transport::TransportMode::HttpSseOnly
                            && m.transport.ws.as_ref().is_some_and(|ws| ws.enable_warmup)
                    })
            });
        let translator = app.engines.with(|e| e.translator.clone());
        let ocr = app.engines.with(|e| e.ocr.clone());
        let cancel = token.clone();
        let job = app.runtime().spawn(async move {
            let read = ocr.read(source.as_deref(), &region, cancel.clone());
            if !warm {
                return read.await;
            }
            // 先发起预热，识别完成后直接翻译，不等待尚未建立的连接。
            tokio::pin!(read);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(foxgloss_ocr::OcrError::Cancelled),
                result = translator.warmup(&agent) => {
                    if let Err(e) = result {
                        log::warn!("预热失败，{e}");
                    }
                    read.await
                }
                result = &mut read => result,
            }
        });
        app.owner.run(move || {
            spawn(async move {
                let result = job.await;
                if token.is_cancelled() {
                    return;
                }
                self.stage.set(Stage::Idle);
                self.status.set(String::new());
                match result {
                    Ok(Ok(doc)) => {
                        self.source.set(doc.full_text.clone());
                        self.ocr_id.set(doc.provider_id.clone());
                        if self.overlay.get_untracked() {
                            let region = self.capture.get().unwrap();
                            let plan =
                                build_render_plan((*region).clone(), &doc, &Default::default());
                            if let Err(e) = PlaceholderOverlayRenderer.render(&plan) {
                                self.status.set(format!("{e}，请使用提字翻译"));
                            }
                        } else {
                            self.translate(app);
                        }
                        self.document.replace(Some(doc));
                    }
                    Ok(Err(e)) => self.error.set(e.to_string()),
                    Err(e) => self.error.set(e.to_string()),
                }
            })
        });
    }

    pub fn copy(self, app: AppStore, original: bool) {
        let text = if original { self.source } else { self.output }.get_untracked();
        match app.desktop().write_clipboard_text(&text) {
            Ok(()) => {
                let next = self.copy_serial.get() + 1;
                self.copy_serial.replace(next);
                if original {
                    self.status.set("已复制原文".into());
                } else {
                    self.copied.set(true);
                }
                set_timeout(Duration::from_millis(1400), move || {
                    if self.copy_serial.get() == next {
                        self.copied.set(false);
                        if self.status.get_untracked() == "已复制原文" {
                            self.status.set(String::new());
                        }
                    }
                });
            }
            Err(e) => self.error.set(e.to_string()),
        }
    }
}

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

use crate::{AppStore, i18n::Localize, windows::Surface};
use foxgloss_overlay::{OverlayRenderer, PlaceholderOverlayRenderer, build_render_plan};
use nsh_core::element::{SignalEquals, signal_with};
use nsh_core::prelude::*;
use tokio::sync::mpsc;

fn merged_document_text(doc: &OcrDocument) -> String {
    if doc.lines.is_empty() {
        foxgloss_ocr::merge_paragraphs_text(&doc.full_text)
    } else {
        foxgloss_ocr::merge_paragraphs(&doc.lines)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    Idle,
    Recognizing,
    Translating,
    Thinking,
}

#[derive(Clone, Copy)]
pub(crate) struct Translation {
    pub surface: Surface,
    pub source: Signal<String>,
    /// A new input, even for repeated copies of the same text. Edits and retries keep their caret.
    pub source_revision: Signal<u64>,
    pub output: Signal<String>,
    pub thoughts: Signal<String>,
    pub protocol: Signal<String>,
    pub status: Signal<&'static str>,
    pub error: Signal<Option<Box<dyn Localize>>>,
    pub stage: Signal<Stage>,
    pub agent: Signal<String>,
    pub language: Signal<String>,
    pub mode: Signal<Option<ReasoningMode>>,
    /// None lets the quick panel open the editor only when the source won't fit.
    pub source_expanded: Signal<Option<bool>>,
    pub show_thoughts: Signal<bool>,
    pub copied: Signal<bool>,
    pub ocr_id: Signal<String>,
    pub merge_paragraphs: Signal<bool>,
    pub capture: Stored<Option<Arc<CaptureRegion>>>,
    pub document: Stored<Option<OcrDocument>>,
    unmerged_source: Stored<Option<String>>,
    pub overlay: Signal<bool>,
    copy_serial: Stored<u64>,
}

impl Translation {
    pub fn new(kind: WindowKind) -> Self {
        Self {
            surface: Surface::new(kind),
            source: signal(String::new()),
            source_revision: signal(0),
            output: signal(String::new()),
            thoughts: signal(String::new()),
            protocol: signal(String::new()),
            status: signal(""),
            error: signal_with(None, SignalEquals::Never),
            stage: signal(Stage::Idle),
            agent: signal(String::new()),
            language: signal(String::new()),
            mode: signal(None),
            source_expanded: signal(None),
            show_thoughts: signal(false),
            copied: signal(false),
            ocr_id: signal(String::new()),
            merge_paragraphs: signal(true),
            capture: stored(None),
            document: stored(None),
            unmerged_source: stored(None),
            overlay: signal(false),
            copy_serial: stored(0),
        }
    }

    pub fn prepare(self, config: &AppConfig, source: String, edit: bool) {
        self.stop();
        self.reset();
        self.source.set(source);
        self.source_expanded.set(edit.then_some(true));
        self.source_revision.update(|revision| *revision += 1);
        self.agent.set(
            config
                .default_agent_profile_id
                .clone()
                .or_else(|| config.agent_profiles.first().map(|a| a.id.clone()))
                .unwrap_or_default(),
        );
        self.language.set(config.target_lang.clone());
        self.ocr_id.set(config.ocr.default_profile_id.clone());
        self.merge_paragraphs.set(config.merge_ocr_paragraphs);
        self.unmerged_source.replace(None);
        self.mode.set(None);
        self.overlay.set(false);
    }

    fn fail(self, error: impl Localize + 'static) {
        self.error.set(Some(Box::new(error)));
    }

    fn reset(self) {
        self.error.set(None);
        self.status.set("");
        self.output.set(String::new());
        self.thoughts.set(String::new());
        self.protocol.set(String::new());
        self.show_thoughts.set(false);
        self.copied.set(false);
    }

    pub fn stop(self) {
        self.surface.task.get().cancel();
        self.finish_thinking(Stage::Idle);
        self.status.set("已停止");
    }

    fn finish_thinking(self, next: Stage) {
        if self.stage.get_untracked() == Stage::Thinking {
            self.show_thoughts.set(false);
        }
        self.stage.set(next);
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
            self.source_expanded.set(Some(true));
            self.status.set("输入原文后翻译");
            return;
        }
        let agent_id = self.agent.get_untracked();
        let Some(policy) = app.config.with_untracked(|c| {
            c.agent_profiles
                .iter()
                .find(|a| a.id == agent_id)
                .map(|a| a.batch_policy.clone())
        }) else {
            self.fail("请先在设置中添加模型和翻译 Agent");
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
        self.status.set("翻译中…");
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
                let mut stream_error = None;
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
                        ReasoningStarted { .. } => self.mark_thinking(expose),
                        ReasoningDelta { delta, .. } => {
                            if !delta.trim().is_empty() {
                                self.mark_thinking(expose);
                            }
                            if expose {
                                self.thoughts.update(|t| t.push_str(&delta));
                            }
                        }
                        ItemDelta { delta, .. } if !delta.is_empty() => {
                            if self.output.with_untracked(String::is_empty) {
                                self.finish_thinking(Stage::Translating);
                                self.status.set("");
                            }
                            self.output.update(|t| t.push_str(&delta));
                            self.copied.set(false);
                        }
                        ItemFinished {
                            translated_text, ..
                        } => {
                            self.finish_thinking(Stage::Translating);
                            self.status.set("");
                            self.output.set(translated_text);
                        }
                        Error { message, .. } => {
                            self.finish_thinking(Stage::Idle);
                            self.status.set("");
                            stream_error = Some(message);
                        }
                        _ => {}
                    }
                }
                let result = job.await;
                if !token.is_cancelled() {
                    self.finish_thinking(Stage::Idle);
                    self.status.set("");
                    match result {
                        Ok(Ok(())) => {
                            if let Some(message) = stream_error {
                                self.fail(message);
                            }
                        }
                        Ok(Err(e)) => self.fail(e),
                        Err(e) => self.fail(e),
                    }
                }
            })
        });
    }

    fn mark_thinking(self, expose: bool) {
        if self.stage.get_untracked() == Stage::Translating
            && self.output.with_untracked(String::is_empty)
        {
            self.stage.set(Stage::Thinking);
            self.status.set("");
            if expose {
                self.show_thoughts.set(true);
            }
        }
    }

    pub fn recognize(self, app: AppStore, source: Option<String>) {
        let region = self.capture.get().expect("提字窗口需要选区");
        let token = self.surface.begin();
        self.reset();
        self.source.set(String::new());
        self.document.replace(None);
        self.unmerged_source.replace(None);
        self.stage.set(Stage::Recognizing);
        self.status.set("正在识别文字…");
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
                self.status.set("");
                match result {
                    Ok(Ok(doc)) => {
                        let text = if self.merge_paragraphs.get_untracked() {
                            merged_document_text(&doc)
                        } else {
                            doc.full_text.clone()
                        };
                        self.unmerged_source.replace(Some(doc.full_text.clone()));
                        self.source.set(text.clone());
                        self.ocr_id.set(doc.provider_id.clone());
                        if !text.trim().is_empty()
                            && app.config.with_untracked(|c| c.auto_copy_ocr_text)
                            && let Err(e) = app.desktop().write_clipboard_text(&text)
                        {
                            log::warn!("自动复制 OCR 原文失败，{e}");
                        }
                        if self.overlay.get_untracked() {
                            let region = self.capture.get().unwrap();
                            let plan =
                                build_render_plan((*region).clone(), &doc, &Default::default());
                            if PlaceholderOverlayRenderer.render(&plan).is_err() {
                                self.status.set("请切换到提字翻译");
                            }
                        } else {
                            self.translate(app);
                        }
                        self.document.replace(Some(doc));
                    }
                    Ok(Err(e)) => self.fail(e),
                    Err(e) => self.fail(e),
                }
            })
        });
    }

    pub fn toggle_merge_paragraphs(self, app: AppStore) {
        let next = !self.merge_paragraphs.get_untracked();
        self.merge_paragraphs.set(next);
        if let Err(e) = app.change(|c| c.merge_ocr_paragraphs = next) {
            log::warn!("保存段落合并设置失败，{e}");
        }
        let current = self.source.get_untracked();
        if current.is_empty() {
            return;
        }
        let updated = if next {
            self.unmerged_source.replace(Some(current.clone()));
            self.document
                .with(|doc| match doc {
                    Some(doc) if doc.full_text == current => Some(merged_document_text(doc)),
                    _ => None,
                })
                .unwrap_or_else(|| foxgloss_ocr::merge_paragraphs_text(&current))
        } else {
            self.unmerged_source
                .with(|raw| raw.clone())
                .or_else(|| self.document.with(|doc| doc.as_ref().map(|d| d.full_text.clone())))
                .unwrap_or_else(|| current.clone())
        };
        if updated != current {
            self.source.set(updated);
            if !self.overlay.get_untracked()
                && self.stage.get_untracked() != Stage::Recognizing
                && !self.source.with_untracked(|s| s.trim().is_empty())
            {
                self.translate(app);
            }
        }
    }

    pub fn copy(self, app: AppStore, original: bool) {
        let text = if original { self.source } else { self.output }.get_untracked();
        match app.desktop().write_clipboard_text(&text) {
            Ok(()) => {
                let next = self.copy_serial.get() + 1;
                self.copy_serial.replace(next);
                if original {
                    self.status.set("已复制原文");
                } else {
                    self.copied.set(true);
                }
                set_timeout(Duration::from_millis(1400), move || {
                    if self.copy_serial.get() == next {
                        self.copied.set(false);
                        if self.status.get_untracked() == "已复制原文" {
                            self.status.set("");
                        }
                    }
                });
            }
            Err(e) => self.fail(e),
        }
    }
}

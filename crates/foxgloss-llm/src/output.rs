use std::collections::HashSet;

use foxgloss_core::translation::{TranslationEvent as Event, TranslationItem};
use serde::Deserialize;
use tokio::sync::{Mutex, mpsc};

use crate::{
    LlmError,
    frame::{Frame, Part},
};

pub(crate) struct Events<'a> {
    id: &'a str,
    sink: &'a mpsc::Sender<Event>,
    transport: Mutex<Option<&'static str>>,
}

impl<'a> Events<'a> {
    pub fn new(id: &'a str, sink: &'a mpsc::Sender<Event>) -> Self {
        Self {
            id,
            sink,
            transport: Mutex::new(None),
        }
    }

    pub async fn send(&self, event: Event) -> Result<(), LlmError> {
        self.sink
            .send(event)
            .await
            .map_err(|_| LlmError::ReceiverClosed)
    }

    async fn start(&self, name: &'static str) -> Result<(), LlmError> {
        let mut transport = self.transport.lock().await;
        if *transport != Some(name) {
            self.send(Event::Started {
                request_id: self.id.into(),
                transport_used: name.into(),
            })
            .await?;
            *transport = Some(name);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Row {
    item_id: String,
    translated_text: String,
}

// HTTP/2 重置后，新流的分词可能变化。按字节核对已发送的部分，只推送新增文字。
#[derive(Default)]
struct Transcript {
    text: String,
    cursor: usize,
}

impl Transcript {
    fn append<'a>(&mut self, delta: &'a str) -> Result<&'a str, LlmError> {
        let prior = &self.text[self.cursor..];
        let same = prior.len().min(delta.len());
        if prior.as_bytes()[..same] != delta.as_bytes()[..same] {
            return Err(LlmError::Protocol("重试内容与已输出的文本不一致".into()));
        }
        self.cursor += delta.len();
        let new = &delta[same..];
        self.text.push_str(new);
        Ok(new)
    }
}

// 有些兼容端点在正文开头使用 <think>，开闭标签均可能跨帧。
// 一旦开始真正的译文，后面的标签按字面保留。
#[derive(Default)]
enum Inline {
    #[default]
    Prefix,
    Thinking,
    AfterThink,
    Text,
}

pub(crate) struct Output<'a> {
    events: &'a Events<'a>,
    single: Option<&'a str>,
    pending: HashSet<&'a str>,
    body: Transcript,
    reasoning: Transcript,
    notified: bool,
    inline: Inline,
    pending_tag: String,
    line_start: usize,
}

impl<'a> Output<'a> {
    pub fn new(events: &'a Events<'a>, items: &'a [TranslationItem]) -> Self {
        Self {
            events,
            single: if let [item] = items {
                Some(&item.item_id)
            } else {
                None
            },
            pending: items.iter().map(|i| i.item_id.as_str()).collect(),
            body: Transcript::default(),
            reasoning: Transcript::default(),
            notified: false,
            inline: Inline::Prefix,
            pending_tag: String::new(),
            line_start: 0,
        }
    }

    pub fn has_output(&self) -> bool {
        self.body.cursor != 0 || !self.body.text.is_empty() || !self.reasoning.text.is_empty()
    }

    pub fn rewind(&mut self) {
        self.body.cursor = 0;
        self.reasoning.cursor = 0;
        self.inline = Inline::Prefix;
        self.pending_tag.clear();
        self.notified = false;
    }

    pub async fn start(&self, transport: &'static str) -> Result<(), LlmError> {
        self.events.start(transport).await
    }

    pub async fn accept(&mut self, frame: Frame<'_>, expose: bool) -> Result<(), LlmError> {
        for part in frame.parts {
            match part {
                Part::Reasoning(s) => self.thought(s, expose).await?,
                Part::Text(s) => self.content(s, expose).await?,
            }
        }
        Ok(())
    }

    async fn thought(&mut self, s: &str, expose: bool) -> Result<(), LlmError> {
        let event = if expose {
            let delta = self.reasoning.append(s)?;
            if delta.is_empty() {
                return Ok(());
            }
            Event::ReasoningDelta {
                request_id: self.events.id.into(),
                item_id: self.single.map(String::from),
                delta: delta.into(),
            }
        } else if !self.notified && !s.trim().is_empty() && self.body.text.is_empty() {
            self.notified = true;
            Event::ReasoningStarted {
                request_id: self.events.id.into(),
                item_id: self.single.map(String::from),
            }
        } else {
            return Ok(());
        };
        self.events.send(event).await
    }

    async fn content(&mut self, chunk: &str, expose: bool) -> Result<(), LlmError> {
        const OPEN: &str = "<think>";
        const CLOSE: &str = "</think>";
        if matches!(self.inline, Inline::Text) {
            return self.text(chunk).await;
        }
        let mut buf = std::mem::take(&mut self.pending_tag);
        buf.push_str(chunk);
        let mut s = buf.as_str();
        if matches!(self.inline, Inline::Prefix) {
            let start = s.trim_start();
            if let Some(rest) = start.strip_prefix(OPEN) {
                self.inline = Inline::Thinking;
                s = rest;
            } else if OPEN.starts_with(start) {
                self.pending_tag = buf;
                return Ok(());
            } else {
                self.inline = Inline::Text;
                return self.text(s).await;
            }
        }
        if matches!(self.inline, Inline::Thinking) {
            if let Some((thought, rest)) = s.split_once(CLOSE) {
                self.thought(thought, expose).await?;
                self.inline = Inline::AfterThink;
                s = rest;
            } else {
                let split = s
                    .rfind('<')
                    .filter(|&i| CLOSE.starts_with(&s[i..]))
                    .unwrap_or(s.len());
                self.pending_tag.push_str(&s[split..]);
                return self.thought(&s[..split], expose).await;
            }
        }
        s = s.trim_start();
        if s.is_empty() {
            return Ok(());
        }
        self.inline = Inline::Text;
        self.text(s).await
    }

    async fn text(&mut self, s: &str) -> Result<(), LlmError> {
        let offset = self.body.text.len();
        let delta = self.body.append(s)?;
        if let Some(id) = self.single {
            if !delta.is_empty() {
                self.delta(id, delta).await?;
            }
        } else {
            for (pos, _) in delta.match_indices('\n') {
                self.row(offset + pos).await?;
            }
        }
        Ok(())
    }

    async fn delta(&self, id: &str, delta: &str) -> Result<(), LlmError> {
        self.events
            .send(Event::ItemDelta {
                request_id: self.events.id.into(),
                item_id: id.into(),
                delta: delta.into(),
            })
            .await
    }

    async fn finished(&self, item_id: String, translated_text: String) -> Result<(), LlmError> {
        self.events
            .send(Event::ItemFinished {
                request_id: self.events.id.into(),
                item_id,
                translated_text,
            })
            .await
    }

    async fn row(&mut self, end: usize) -> Result<(), LlmError> {
        let line = self.body.text[self.line_start..end].trim();
        self.line_start = end + 1;
        if line.is_empty() {
            return Ok(());
        }
        let Row {
            item_id,
            translated_text,
        } = serde_json::from_str(line)?;
        if !self.pending.remove(item_id.as_str()) {
            return Err(LlmError::Parse(format!("未知或重复的 item_id {item_id}")));
        }
        self.delta(&item_id, &translated_text).await?;
        self.finished(item_id, translated_text).await
    }

    pub async fn finish(&mut self) -> Result<(), LlmError> {
        if matches!(self.inline, Inline::Thinking) {
            return Err(LlmError::Parse("思考标签未闭合，未收到译文".into()));
        }
        if !self.pending_tag.is_empty() {
            let text = std::mem::take(&mut self.pending_tag);
            self.text(&text).await?;
        }
        if self.body.cursor != self.body.text.len()
            || self.reasoning.cursor != self.reasoning.text.len()
        {
            return Err(LlmError::Protocol("重试响应短于已输出的文本".into()));
        }
        if let Some(id) = self.single {
            if self.body.text.is_empty() {
                return Err(LlmError::Parse("响应缺少译文".into()));
            }
            let text = std::mem::take(&mut self.body.text);
            return self.finished(id.into(), text).await;
        }
        if self.line_start < self.body.text.len() {
            self.row(self.body.text.len()).await?;
        }
        if !self.pending.is_empty() {
            return Err(LlmError::Parse(format!(
                "缺少译文，item_id {:?}",
                self.pending
            )));
        }
        Ok(())
    }
}

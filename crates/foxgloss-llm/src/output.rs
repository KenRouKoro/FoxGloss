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

pub(crate) struct Output<'a> {
    events: &'a Events<'a>,
    single: Option<&'a str>,
    pending: HashSet<&'a str>,
    body: Transcript,
    reasoning: Transcript,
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
            line_start: 0,
        }
    }

    pub fn has_output(&self) -> bool {
        self.body.cursor != 0 || !self.body.text.is_empty() || !self.reasoning.text.is_empty()
    }

    pub fn rewind(&mut self) {
        self.body.cursor = 0;
        self.reasoning.cursor = 0;
    }

    pub async fn start(&self, transport: &'static str) -> Result<(), LlmError> {
        self.events.start(transport).await
    }

    pub async fn accept(&mut self, frame: Frame<'_>, expose: bool) -> Result<(), LlmError> {
        for part in frame.parts {
            match part {
                Part::Reasoning(s) if expose => {
                    let delta = self.reasoning.append(s)?;
                    if !delta.is_empty() {
                        self.events
                            .send(Event::ReasoningDelta {
                                request_id: self.events.id.into(),
                                item_id: self.single.map(String::from),
                                delta: delta.into(),
                            })
                            .await?;
                    }
                }
                Part::Reasoning(_) => {}
                Part::Text(s) => {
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
                }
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

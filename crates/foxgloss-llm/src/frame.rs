use foxgloss_core::{config::ProviderKind, transport::WsProtocolPreset};
use serde_json::Value;
use serde_json_path::JsonPath;

use crate::LlmError;

#[derive(Default)]
pub(crate) struct Usage {
    pub id: Option<String>,
    pub input: Option<u32>,
    pub output: Option<u32>,
}

impl Usage {
    fn read(&mut self, usage: &Value, input: &str, output: &str) -> Result<(), LlmError> {
        for (name, field) in [(input, &mut self.input), (output, &mut self.output)] {
            if let Some(count) = usage.get(name) {
                *field = Some(serde_json::from_value(count.clone())?);
            }
        }
        Ok(())
    }
}

pub(crate) enum Part<'a> {
    Text(&'a str),
    Reasoning(&'a str),
}

#[derive(Default)]
pub(crate) struct Frame<'a> {
    pub parts: Vec<Part<'a>>,
    pub done: bool,
}

fn text(value: &Value) -> Result<&str, LlmError> {
    value
        .as_str()
        .ok_or_else(|| LlmError::Parse("增量字段应为字符串".into()))
}

fn remote(value: &Value) -> LlmError {
    let message = value.get("message").unwrap_or(value);
    LlmError::Remote(match message.as_str() {
        Some(s) => s.into(),
        None => message.to_string(),
    })
}

#[derive(Default)]
pub(crate) struct Decoder {
    pub usage: Usage,
    pub chat_finished: bool,
}

impl Decoder {
    pub fn sse<'a>(
        &mut self,
        provider: ProviderKind,
        event: &str,
        data: &'a Value,
    ) -> Result<Frame<'a>, LlmError> {
        if !data["error"].is_null() {
            return Err(remote(&data["error"]));
        }
        if event == "error" {
            return Err(remote(data));
        }
        match provider {
            ProviderKind::OpenAiResponses => self.responses(event, data),
            ProviderKind::Gemini => self.gemini(data),
            _ => self.chat(data),
        }
    }

    pub fn responses<'a>(&mut self, event: &str, data: &'a Value) -> Result<Frame<'a>, LlmError> {
        let mut frame = Frame::default();
        let kind = data["type"].as_str().unwrap_or(event);
        match kind {
            "response.output_text.delta" => frame.parts.push(Part::Text(text(&data["delta"])?)),
            "response.reasoning_text.delta"
            | "response.reasoning_summary_text.delta"
            | "response.reasoning.delta" => {
                frame.parts.push(Part::Reasoning(text(&data["delta"])?))
            }
            "response.created" | "response.completed" => {
                let response = &data["response"];
                if let Some(id) = response["id"].as_str() {
                    self.usage.id = Some(id.into());
                }
                self.usage
                    .read(&response["usage"], "input_tokens", "output_tokens")?;
                frame.done = kind == "response.completed";
            }
            "error" => return Err(remote(data.get("error").unwrap_or(data))),
            "response.failed" => return Err(remote(&data["response"]["error"])),
            "response.incomplete" => return Err(remote(&data["response"]["incomplete_details"])),
            "response.refusal.delta" => return Err(remote(&data["delta"])),
            "" | "message" => return Err(LlmError::Parse("Responses 帧缺少事件类型".into())),
            "response.cancelled" => return Err(LlmError::GenerationCancelled),
            _ if kind.starts_with("response.") => {} // 生命周期事件不包含译文。
            _ => return Err(LlmError::Protocol(format!("未知 Responses 事件 {kind}"))),
        }
        Ok(frame)
    }

    fn chat<'a>(&mut self, data: &'a Value) -> Result<Frame<'a>, LlmError> {
        self.usage
            .read(&data["usage"], "prompt_tokens", "completion_tokens")?;
        let mut frame = Frame::default();
        let Some(choice) = data["choices"].get(0) else {
            if data.get("usage").is_some() {
                return Ok(frame);
            }
            return Err(LlmError::Parse("Chat 响应缺少 choices".into()));
        };
        let delta = &choice["delta"];
        if !delta.is_object() && choice["finish_reason"].is_null() {
            return Err(LlmError::Parse("Chat 响应缺少 delta".into()));
        }
        for key in ["reasoning_content", "reasoning", "thinking", "think"] {
            if let Some(s) = delta[key].as_str().filter(|s| !s.is_empty()) {
                frame.parts.push(Part::Reasoning(s));
                break;
            }
        }
        if !delta["content"].is_null() {
            frame.parts.push(Part::Text(text(&delta["content"])?));
        }
        match choice["finish_reason"].as_str() {
            Some("stop") => self.chat_finished = true,
            Some(reason) => return Err(LlmError::GenerationInterrupted(reason.into())),
            None => {}
        }
        Ok(frame)
    }

    fn gemini<'a>(&mut self, data: &'a Value) -> Result<Frame<'a>, LlmError> {
        self.usage.read(
            &data["usageMetadata"],
            "promptTokenCount",
            "candidatesTokenCount",
        )?;
        if let Some(reason) = data["promptFeedback"].get("blockReason") {
            return Err(remote(reason));
        }
        let mut frame = Frame::default();
        let candidate = &data["candidates"][0];
        if let Some(parts) = candidate["content"]["parts"].as_array() {
            for part in parts {
                if let Some(s) = part.get("text") {
                    let thought = match part.get("thought") {
                        Some(Value::Bool(value)) => *value,
                        None => false,
                        _ => return Err(LlmError::Parse("Gemini thought 应为布尔值".into())),
                    };
                    frame.parts.push(if thought {
                        Part::Reasoning(text(s)?)
                    } else {
                        Part::Text(text(s)?)
                    });
                }
            }
        }
        match candidate["finishReason"].as_str() {
            Some("STOP") => frame.done = true,
            Some(reason) => return Err(LlmError::GenerationInterrupted(reason.into())),
            None if candidate.is_null() => {
                return Err(LlmError::Parse("Gemini 响应缺少候选项".into()));
            }
            None => {}
        }
        Ok(frame)
    }
}

pub(crate) enum WsFrameCodec {
    Responses,
    Generic {
        body: JsonPath,
        reasoning: Option<JsonPath>,
        done: JsonPath,
        expected: Value,
        error: Option<JsonPath>,
    },
}

impl WsFrameCodec {
    pub fn new(preset: &WsProtocolPreset) -> Result<Self, LlmError> {
        let parse = |s: &str| {
            JsonPath::parse(s)
                .map_err(|e| LlmError::InvalidConfig(format!("JSON 路径 {s} 无效，{e}")))
        };
        Ok(match preset {
            WsProtocolPreset::OpenAiResponses { .. } => Self::Responses,
            WsProtocolPreset::GenericJson {
                delta_text_path,
                delta_reasoning_path,
                done_match_path,
                done_match_value,
                error_path,
                ..
            } => Self::Generic {
                body: parse(delta_text_path)?,
                reasoning: delta_reasoning_path.as_deref().map(parse).transpose()?,
                done: parse(done_match_path)?,
                expected: done_match_value.clone(),
                error: error_path.as_deref().map(parse).transpose()?,
            },
        })
    }

    pub fn decode<'b>(
        &self,
        decoder: &mut Decoder,
        data: &'b Value,
    ) -> Result<Frame<'b>, LlmError> {
        let Self::Generic {
            body,
            reasoning,
            done,
            expected,
            error,
        } = self
        else {
            return decoder.responses("", data);
        };
        if let Some(path) = error
            && let Some(err) = path.query(data).all().into_iter().find(|e| !e.is_null())
        {
            return Err(remote(err));
        }
        let mut frame = Frame::default();
        if let Some(path) = reasoning {
            for part in path.query(data).all().into_iter().filter(|v| !v.is_null()) {
                frame.parts.push(Part::Reasoning(text(part)?));
            }
        }
        for part in body.query(data).all().into_iter().filter(|v| !v.is_null()) {
            frame.parts.push(Part::Text(text(part)?));
        }
        frame.done = done.query(data).all().contains(&expected);
        Ok(frame)
    }
}

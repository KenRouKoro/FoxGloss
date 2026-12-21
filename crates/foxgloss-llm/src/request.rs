use foxgloss_core::{
    config::{AgentProfile, ModelProfile, ProviderKind},
    reasoning::{ReasoningEffort, ReasoningMode, ReasoningWireStyle},
    translation::{TranslationBatchRequest, TranslationItem},
};
use serde_json::{Value, json};

use crate::LlmError;

pub(crate) struct Prompt<'a> {
    pub id: &'a str,
    pub system: String,
    pub user: String,
    pub previous: Option<&'a str>,
    pub mode: Option<ReasoningMode>,
}

impl<'a> Prompt<'a> {
    pub fn translate(
        agent: &AgentProfile,
        request: &'a TranslationBatchRequest,
        items: &[TranslationItem],
    ) -> Result<Self, LlmError> {
        let source = request.source_lang.as_deref().unwrap_or("auto");
        let target = &request.target_lang;
        let template = agent
            .prompt_template
            .replace("{{source_lang}}", source)
            .replace("{{target_lang}}", target);
        let ctx = &request.context;
        let context = json!({
            "domain_hint": ctx.domain_hint,
            "surrounding_summary": ctx.surrounding_summary,
            "glossary": ctx.glossary,
            "extracted_keywords": ctx.extracted_keywords,
            "recent_memory": ctx.recent_memory,
        });
        let (format, user) = if let [item] = items {
            ("仅返回译文，保留原文的换行。", item.source_text.clone())
        } else {
            let mut lines = String::new();
            for item in items {
                lines.push_str(&serde_json::to_string(item)?);
                lines.push('\n');
            }
            (
                r#"输入和输出均为 NDJSON。逐条翻译 source_text，每个 item_id 只返回一行 {"item_id":"原 ID","translated_text":"译文"}。不要输出代码围栏。"#,
                lines,
            )
        };
        Ok(Self {
            id: &request.request_id,
            system: format!(
                "{template}\n将用户提供的文本从 {source} 翻译成 {target}。auto 表示自动识别。参考上下文和术语表，保持译名一致。\n{context}\n{format}"
            ),
            user,
            previous: ctx.remote_previous_response_id.as_deref(),
            mode: request.reasoning_override.or(agent.reasoning_override),
        })
    }

    pub fn warmup(agent: &AgentProfile) -> Self {
        Self {
            id: "warmup",
            system: agent.prompt_template.clone(),
            user: String::new(),
            previous: None,
            mode: agent.reasoning_override,
        }
    }

    pub fn probe() -> Self {
        Self {
            id: "connection-test",
            system: "Reply with OK.".into(),
            user: "ping".into(),
            previous: None,
            mode: None,
        }
    }
}

pub(crate) struct Request<'a> {
    pub profile: &'a ModelProfile,
    pub prompt: &'a Prompt<'a>,
    pub model: &'a str,
    pub extra: Value,
    pub expose: bool,
    pub key: Option<&'a str>,
}

impl<'a> Request<'a> {
    pub fn new(
        profile: &'a ModelProfile,
        prompt: &'a Prompt<'a>,
        key: Option<&'a str>,
    ) -> Result<Self, LlmError> {
        let config = &profile.reasoning;
        let mode = prompt.mode.unwrap_or(config.mode);
        let enabled = mode == ReasoningMode::Enabled;
        let mut req = Self {
            profile,
            prompt,
            model: &profile.model,
            extra: json!({}),
            expose: enabled && config.expose_reasoning_stream,
            key,
        };
        if mode == ReasoningMode::Inherit {
            return Ok(req);
        }

        let effort = if enabled {
            config.effort.unwrap_or(ReasoningEffort::Medium)
        } else {
            ReasoningEffort::None
        };
        use ReasoningWireStyle::*;
        req.extra = match &config.wire_style {
            ModelSwitch {
                non_reasoning_model,
                reasoning_model,
            } => {
                req.model = if enabled {
                    reasoning_model
                } else {
                    non_reasoning_model
                };
                json!({})
            }
            ThinkingTypeObject => {
                json!({"thinking":{"type":if enabled { "enabled" } else { "disabled" }}})
            }
            EnableThinkingBool => json!({"enable_thinking":enabled}),
            OpenAiResponsesEffort => {
                let mut reasoning = json!({"effort":effort});
                if req.expose {
                    reasoning["summary"] = json!("auto");
                }
                json!({"reasoning":reasoning})
            }
            OpenAiChatEffort => json!({"reasoning_effort":effort}),
            GeminiThinkingBudget => {
                let budget = if enabled {
                    config.budget_tokens.map_or(-1, i64::from)
                } else {
                    0
                };
                let mut thinking = json!({"thinkingBudget":budget});
                if req.expose {
                    thinking["includeThoughts"] = json!(true);
                }
                json!({"generationConfig":{"thinkingConfig":thinking}})
            }
            CustomPatch {
                disabled_patch,
                enabled_patch,
            } => {
                let patch = if enabled {
                    enabled_patch
                } else {
                    disabled_patch
                };
                if !patch.is_object() {
                    return Err(LlmError::InvalidConfig("推理参数必须是 JSON 对象".into()));
                }
                req.render(patch, false)?
            }
        };
        Ok(req)
    }

    pub fn endpoint(&self, template: &str) -> Result<String, LlmError> {
        let encode = |s: &str| form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
        let mut url = template.replace("{{model}}", &encode(self.model));
        if template.contains("{{api_key}}") {
            url = url.replace("{{api_key}}", &encode(self.api_key()?));
        }
        Ok(url)
    }

    pub fn api_key(&self) -> Result<&str, LlmError> {
        self.key
            .ok_or_else(|| LlmError::MissingSecret(self.profile.id.clone()))
    }

    fn messages(&self) -> Value {
        json!([
            {"role":"system","content":self.prompt.system},
            {"role":"user","content":self.prompt.user}
        ])
    }

    // 对整个占位符保留 JSON 类型。只扫描模板，原文中的花括号按原样发送。
    pub fn render(&self, template: &Value, allow_extra: bool) -> Result<Value, LlmError> {
        match template {
            Value::Object(map) => map
                .iter()
                .map(|(k, v)| Ok((k.clone(), self.render(v, allow_extra)?)))
                .collect::<Result<_, _>>()
                .map(Value::Object),
            Value::Array(array) => array
                .iter()
                .map(|v| self.render(v, allow_extra))
                .collect::<Result<_, _>>()
                .map(Value::Array),
            Value::String(s) => {
                let mut rest = s.as_str();
                let mut rendered = String::new();
                while let Some((prefix, tail)) = rest.split_once("{{") {
                    rendered.push_str(prefix);
                    let (name, suffix) = tail
                        .split_once("}}")
                        .ok_or_else(|| LlmError::InvalidConfig("模板占位符缺少结束符".into()))?;
                    let value = match name {
                        "model" => json!(self.model),
                        "system" => json!(self.prompt.system),
                        "request_id" => json!(self.prompt.id),
                        "messages" => self.messages(),
                        "extra" if allow_extra => self.extra.clone(),
                        "api_key" => json!(self.api_key()?),
                        _ => return Err(LlmError::InvalidConfig(format!("未知模板变量 {name}"))),
                    };
                    if rendered.is_empty() && suffix.is_empty() && s == rest {
                        return Ok(value);
                    }
                    if let Some(text) = value.as_str() {
                        rendered.push_str(text);
                    } else {
                        rendered.push_str(&value.to_string());
                    }
                    rest = suffix;
                }
                rendered.push_str(rest);
                Ok(Value::String(rendered))
            }
            value => Ok(value.clone()),
        }
    }

    fn responses(&self, store: bool, warmup: bool) -> Value {
        let mut body = json!({
            "model":self.model, "instructions":self.prompt.system, "store":store,
            "input": if warmup { json!([]) } else { json!([{"role":"user","content":self.prompt.user}]) }
        });
        if let Some(id) = self.prompt.previous {
            body["previous_response_id"] = json!(id);
        }
        merge(&mut body, &self.extra);
        body
    }

    pub fn response_create(&self, store: bool, warmup: bool, warm_id: Option<&str>) -> Value {
        let mut body = self.responses(store, warmup);
        body["type"] = json!("response.create");
        if warmup {
            body["generate"] = json!(false);
        } else if self.prompt.previous.is_none()
            && let Some(id) = warm_id
        {
            body["previous_response_id"] = json!(id);
        }
        body
    }

    pub fn http_body(&self) -> Value {
        match self.profile.provider {
            ProviderKind::OpenAiResponses => {
                let mut body = self.responses(false, false);
                body["stream"] = json!(true);
                body
            }
            ProviderKind::Gemini => {
                let mut body = json!({
                    "systemInstruction":{"parts":[{"text":self.prompt.system}]},
                    "contents":[{"role":"user","parts":[{"text":self.prompt.user}]}],
                });
                merge(&mut body, &self.extra);
                body
            }
            _ => {
                let mut body = json!({"model":self.model,"stream":true,"messages":self.messages()});
                merge(&mut body, &self.extra);
                body
            }
        }
    }
}

fn merge(dst: &mut Value, patch: &Value) {
    if let (Value::Object(fields), Value::Object(updates)) = (&mut *dst, patch) {
        for (key, value) in updates {
            merge(fields.entry(key).or_insert(Value::Null), value);
        }
    } else {
        *dst = patch.clone();
    }
}

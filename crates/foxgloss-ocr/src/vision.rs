use std::{sync::Arc, time::Instant};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use foxgloss_core::{
    config::{ModelProfile, ProviderKind},
    secrets::SecretStore,
};
use reqwest::Url;
use serde_json::{Value, json};

use crate::{
    CancellationToken, CaptureRegion, OcrDocument, OcrError, OcrLine, OcrOptions, OcrProvider,
    OcrUnavailableReason, check_cancel,
    document::{document, line, parse_bbox, plain_lines},
    encode_png,
    http::{Credentials, Http, endpoint, with_query_key},
};

/// 使用模型配置中的完整 HTTP 地址，Gemini 路径可包含 `{{model}}`。
/// 请求坐标时，模型按阅读顺序返回 `{"lines":[{"text":"示例","bbox":[x,y,width,height]}]}`。
pub struct VisionLlmOcr {
    id: String,
    provider: ProviderKind,
    model: String,
    url: Url,
    http: Http,
    credentials: Credentials,
    prompt: String,
    request_bbox_json: bool,
}

impl VisionLlmOcr {
    pub fn new(
        id: impl Into<String>,
        model: &ModelProfile,
        store: Arc<dyn SecretStore>,
        prompt_override: Option<String>,
        request_bbox_json: bool,
    ) -> Result<Self, String> {
        if !model.supports_vision {
            return Err(format!("模型 {} 不支持图片输入", model.id));
        }
        if model.model.trim().is_empty() {
            return Err(format!("视觉模型配置 {} 缺少模型名称", model.id));
        }
        let raw = model
            .transport
            .http_endpoint
            .as_ref()
            .ok_or_else(|| format!("模型 {} 未设置 HTTP 地址", model.id))?;
        let url = endpoint(&raw.replace("{{model}}", &model.model))?;
        if url.query_pairs().any(|(_, v)| v.contains("{{api_key}}")) && model.secret_ref.is_none() {
            return Err("模型地址含 {{api_key}}，请指定 secret_ref".into());
        }
        Ok(Self {
            id: id.into(),
            provider: model.provider,
            model: model.model.clone(),
            url,
            http: Http::new(&model.transport.http_compat)?,
            credentials: Credentials {
                store,
                secret_ref: model.secret_ref.clone(),
            },
            prompt: prompt_override.unwrap_or_else(|| {
                "按阅读顺序逐行抄录图片中的文字，保留原文和换行，不翻译，不解释。".into()
            }),
            request_bbox_json,
        })
    }

    fn body(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        boxes: bool,
    ) -> Result<Value, OcrError> {
        let image = STANDARD.encode(encode_png(region)?);
        let mut prompt = self.prompt.clone();
        if let Some(tag) = &opts.language_tag {
            prompt.push_str(&format!("\n识别语言为 {tag}。"));
        }
        if boxes {
            prompt.push_str(&format!(
                "\n图像为 {}×{} 像素，以左上角为原点。每行给出像素坐标 [x,y,width,height]。只输出 JSON，格式为 ",
                region.width,region.height
            ));
            prompt.push_str(r#"{"lines":[{"text":"文字","bbox":[10,20,80,15]}]}"#);
        } else {
            prompt.push_str("\n只输出原文。");
        }
        Ok(match self.provider {
            ProviderKind::OpenAiResponses => json!({
                "model": self.model, "store": false,
                "input":[{"role":"user","content":[
                    {"type":"input_text","text":prompt},
                    {"type":"input_image","image_url":format!("data:image/png;base64,{image}")}
                ]}]
            }),
            ProviderKind::Gemini => json!({
                "contents":[{"role":"user","parts":[
                    {"text":prompt},
                    {"inline_data":{"mime_type":"image/png","data":image}}
                ]}]
            }),
            ProviderKind::OpenAiChatCompletions
            | ProviderKind::OpenAiCompatible
            | ProviderKind::DeepSeek
            | ProviderKind::Qwen
            | ProviderKind::Generic => json!({
                "model": self.model,
                "messages":[{"role":"user","content":[
                    {"type":"text","text":prompt},
                    {"type":"image_url","image_url":{"url":format!("data:image/png;base64,{image}")}}
                ]}]
            }),
        })
    }

    fn output(&self, response: &Value) -> Result<String, OcrError> {
        let missing =
            || OcrError::InvalidResponse(format!("{:?} 响应中缺少识别文本", self.provider));
        let parts = match self.provider {
            ProviderKind::OpenAiResponses => {
                if let Some(s) = response["output_text"].as_str() {
                    return Ok(s.into());
                }
                response["output"]
                    .as_array()
                    .ok_or_else(missing)?
                    .iter()
                    .filter_map(|item| item["content"].as_array())
                    .flatten()
                    .filter(|part| part["type"] == "output_text")
                    .collect::<Vec<_>>()
            }
            ProviderKind::Gemini => response["candidates"][0]["content"]["parts"]
                .as_array()
                .ok_or_else(missing)?
                .iter()
                .filter(|part| part["thought"] != true)
                .collect(),
            _ => {
                return response["choices"][0]["message"]["content"]
                    .as_str()
                    .map(String::from)
                    .ok_or_else(missing);
            }
        };
        if parts.is_empty() {
            return Err(missing());
        }
        parts
            .into_iter()
            .map(|p| p["text"].as_str().ok_or_else(missing))
            .collect()
    }
}

fn json_lines(output: &str) -> Result<Vec<OcrLine>, OcrError> {
    let text = output.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .unwrap_or(text);
    let data: Value = serde_json::from_str(text)
        .map_err(|e| OcrError::InvalidResponse(format!("视觉模型 JSON 无效，{e}")))?;
    let rows = data
        .get("lines")
        .unwrap_or(&data)
        .as_array()
        .ok_or_else(|| OcrError::InvalidResponse("视觉模型未返回 lines 数组".into()))?;
    rows.iter()
        .enumerate()
        .map(|(i, item)| {
            let text = item["text"]
                .as_str()
                .ok_or_else(|| OcrError::InvalidResponse(format!("第 {} 行缺少 text", i + 1)))?;
            let bbox = parse_bbox(&item["bbox"])?;
            Ok(line(i, text, Some(bbox)))
        })
        .collect()
}

#[async_trait]
impl OcrProvider for VisionLlmOcr {
    fn id(&self) -> &str {
        &self.id
    }

    fn is_available(&self) -> Result<(), OcrUnavailableReason> {
        self.credentials.read().map(drop)
    }

    async fn recognize(
        &self,
        region: &CaptureRegion,
        opts: &OcrOptions,
        cancel: CancellationToken,
    ) -> Result<OcrDocument, OcrError> {
        check_cancel(&cancel)?;
        let start = Instant::now();
        let key = self.credentials.read()?;
        let boxes = self.request_bbox_json && opts.include_bboxes;
        let body = self.body(region, opts, boxes)?;
        let response = self
            .http
            .json(cancel, |client| {
                let mut request = client
                    .post(with_query_key(
                        &self.url,
                        key.as_deref().unwrap_or_default(),
                    ))
                    .json(&body);
                if let Some(key) = &key
                    && !self
                        .url
                        .query_pairs()
                        .any(|(_, v)| v.contains("{{api_key}}"))
                {
                    request = match self.provider {
                        ProviderKind::Gemini => request.header("x-goog-api-key", key),
                        _ => request.bearer_auth(key),
                    };
                }
                Ok(request)
            })
            .await?;
        let text = self.output(&response)?;
        let rows = if boxes {
            json_lines(&text)?
        } else {
            plain_lines(&text)
        };
        document(self.id(), rows, boxes, start)
    }
}

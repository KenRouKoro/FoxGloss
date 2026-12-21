use std::{sync::Arc, time::Instant};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use foxgloss_core::{
    ocr::{HttpOcrPayloadMode, OcrProviderConfig},
    secrets::SecretStore,
};
use reqwest::{
    Client, Method, RequestBuilder, Url,
    header::HeaderName,
    multipart::{Form, Part},
};
use serde_json::{Value, json};
use serde_json_path::JsonPath;

use crate::{
    CancellationToken, CaptureRegion, OcrDocument, OcrError, OcrLine, OcrOptions, OcrProvider,
    OcrUnavailableReason, check_cancel,
    document::{document, line, parse_bbox, plain_lines},
    encode_png,
    http::{Credentials, Http, endpoint, with_query_key},
};

/// JSON 模板中的占位符放在字符串值里。Multipart 模式以 image 字段上传 PNG，
/// 模板为附加表单字段组成的 JSON 对象。未指定密钥占位符时使用 Bearer 鉴权。
/// 支持 `{{image_base64}}`、`{{mime}}`、`{{language}}`、`{{api_key}}`。
/// 文字和坐标路径按顺序配对，如 `$.lines[*].text` 和 `$.lines[*].bbox`。
/// 每个坐标可以是 `[x,y,width,height]`、矩形对象或四个顶点。
pub struct GenericHttpOcr {
    id: String,
    http: Http,
    url: Url,
    method: Method,
    headers: Vec<(HeaderName, String)>,
    credentials: Credentials,
    bearer: bool,
    mode: HttpOcrPayloadMode,
    template: Value,
    text: JsonPath,
    bbox: Option<JsonPath>,
}

fn path(input: &str) -> Result<JsonPath, String> {
    JsonPath::parse(input).map_err(|e| format!("JSONPath {input} 无效，{e}"))
}

impl GenericHttpOcr {
    pub fn new(
        id: impl Into<String>,
        config: &OcrProviderConfig,
        store: Arc<dyn SecretStore>,
    ) -> Result<Self, String> {
        let OcrProviderConfig::GenericHttp {
            endpoint: raw,
            method,
            headers,
            secret_ref,
            payload_mode,
            body_template,
            text_json_path,
            bbox_json_path,
            http_compat,
        } = config
        else {
            return Err("需要 GenericHttp 配置".into());
        };
        let url = endpoint(raw)?;
        let has_key = url.query_pairs().any(|(_, v)| v.contains("{{api_key}}"))
            || headers.iter().any(|(_, v)| v.contains("{{api_key}}"))
            || body_template
                .as_ref()
                .is_some_and(|s| s.contains("{{api_key}}"));
        if has_key && secret_ref.is_none() {
            return Err("模板含 {{api_key}}，请指定 secret_ref".into());
        }
        let template = match body_template {
            Some(text) => {
                serde_json::from_str(text).map_err(|e| format!("请求模板 JSON 无效，{e}"))?
            }
            None if *payload_mode == HttpOcrPayloadMode::Base64Json => json!({
                "image_base64":"{{image_base64}}", "mime":"{{mime}}", "language":"{{language}}"
            }),
            None => json!({"language":"{{language}}"}),
        };
        match payload_mode {
            HttpOcrPayloadMode::MultipartForm if !template.is_object() => {
                return Err("Multipart 附加字段必须是 JSON 对象".into());
            }
            HttpOcrPayloadMode::Base64Json
                if body_template
                    .as_ref()
                    .is_some_and(|s| !s.contains("{{image_base64}}")) =>
            {
                return Err("JSON 请求模板缺少 {{image_base64}}".into());
            }
            _ => (),
        }
        let headers = headers
            .iter()
            .map(|(k, v)| {
                k.parse::<HeaderName>()
                    .map(|name| (name, v.clone()))
                    .map_err(|e| format!("请求头名称 {k} 无效，{e}"))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            id: id.into(),
            http: Http::new(http_compat)?,
            url,
            method: method
                .to_ascii_uppercase()
                .parse()
                .map_err(|e| format!("HTTP 方法无效，{e}"))?,
            headers,
            credentials: Credentials {
                store,
                secret_ref: secret_ref.clone(),
            },
            bearer: !has_key,
            mode: *payload_mode,
            template,
            text: path(text_json_path)?,
            bbox: bbox_json_path.as_deref().map(path).transpose()?,
        })
    }

    fn request(
        &self,
        client: &Client,
        key: Option<&str>,
        png: &[u8],
        body: &Value,
    ) -> Result<RequestBuilder, OcrError> {
        let mut req = client.request(
            self.method.clone(),
            with_query_key(&self.url, key.unwrap_or_default()),
        );
        if let Some(key) = key
            && self.bearer
        {
            req = req.bearer_auth(key);
        }
        for (header, value) in &self.headers {
            req = req.header(
                header,
                value.replace("{{api_key}}", key.unwrap_or_default()),
            );
        }
        match self.mode {
            HttpOcrPayloadMode::Base64Json => Ok(req.json(body)),
            HttpOcrPayloadMode::MultipartForm => {
                let image = Part::bytes(png.to_vec())
                    .file_name("screenshot.png")
                    .mime_str("image/png")
                    .map_err(|e| OcrError::InvalidConfig(e.to_string()))?;
                let mut form = Form::new().part("image", image);
                for (k, v) in body.as_object().unwrap() {
                    let text = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    form = form.text(k.clone(), text);
                }
                Ok(req.multipart(form))
            }
        }
    }
}

fn expand(value: &mut Value, png: &[u8], lang: &str, key: &str) {
    match value {
        Value::Object(map) => map.values_mut().for_each(|v| expand(v, png, lang, key)),
        Value::Array(items) => items.iter_mut().for_each(|v| expand(v, png, lang, key)),
        Value::String(s) => {
            *s = s
                .replace("{{mime}}", "image/png")
                .replace("{{language}}", lang)
                .replace("{{api_key}}", key);
            if s.contains("{{image_base64}}") {
                *s = s.replace("{{image_base64}}", &STANDARD.encode(png));
            }
        }
        _ => (),
    }
}

fn extract(
    data: &Value,
    text: &JsonPath,
    bbox: Option<&JsonPath>,
) -> Result<Vec<OcrLine>, OcrError> {
    let mut values = text.query(data).all();
    match values.as_slice() {
        [] => {
            return Err(OcrError::InvalidResponse(format!(
                "JSONPath {text} 未匹配文字"
            )));
        }
        [Value::Array(items)] => values = items.iter().collect(),
        [Value::String(s)] if bbox.is_none() => return Ok(plain_lines(s)),
        _ => (),
    }
    let mut rows = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            v.as_str().map(|s| line(i, s, None)).ok_or_else(|| {
                OcrError::InvalidResponse(format!("{text} 第 {} 项不是字符串", i + 1))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(path) = bbox {
        let mut boxes = path.query(data).all();
        if let [Value::Array(items)] = boxes.as_slice()
            && (rows.len() != 1 || items.len() == 1)
        {
            boxes = items.iter().collect();
        }
        if boxes.len() != rows.len() {
            return Err(OcrError::InvalidResponse(format!(
                "文字共 {} 行，{path} 匹配 {} 个坐标",
                rows.len(),
                boxes.len()
            )));
        }
        for (row, bbox) in rows.iter_mut().zip(boxes) {
            row.bbox = Some(parse_bbox(bbox)?);
        }
    }
    Ok(rows)
}

#[async_trait]
impl OcrProvider for GenericHttpOcr {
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
        let png = encode_png(region)?;
        let mut body = self.template.clone();
        expand(
            &mut body,
            &png,
            opts.language_tag.as_deref().unwrap_or("auto"),
            key.as_deref().unwrap_or_default(),
        );
        let response = self
            .http
            .json(cancel, |client| {
                self.request(client, key.as_deref(), &png, &body)
            })
            .await?;
        let bbox = if opts.include_bboxes {
            self.bbox.as_ref()
        } else {
            None
        };
        document(
            self.id(),
            extract(&response, &self.text, bbox)?,
            opts.include_bboxes,
            start,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_scalar_and_array_json_paths() {
        let data = json!({"data":{"text":"one\ntwo"}, "lines":[
            {"text":"one","area":[1,2,3,4]},
            {"text":"two","area":[[10,3],[13,4],[14,8],[10,7]]}
        ]});
        let scalar = extract(&data, &path("$.data.text").unwrap(), None).unwrap();
        let text = path("$.lines[*].text").unwrap();
        let bbox = path("$.lines[*].area").unwrap();
        let rows = extract(&data, &text, Some(&bbox)).unwrap();
        assert_eq!(scalar.len(), 2);
        assert_eq!(rows[0].text, scalar[0].text);
        assert_eq!(rows[1].text, "two");
        assert_eq!(rows[0].bbox.unwrap().height, 4.);
        assert_eq!(rows[1].bbox.unwrap().quad.unwrap()[2], (14., 8.));
        assert!(extract(&data, &path("$.absent").unwrap(), None).is_err());
        assert!(path("$.lines[").is_err());
        assert!(extract(&data, &text, Some(&path("$.lines[0].area").unwrap())).is_err());
    }
}

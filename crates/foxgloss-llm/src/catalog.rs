//! Provider defaults and discovery for an unsaved model profile.
use std::{collections::BTreeSet, time::Duration};

use foxgloss_core::{
    config::ProviderKind,
    transport::{HttpCompatConfig, HttpVersionPolicy},
};
use reqwest::{Client, Url};
use serde_json::Value;

use crate::{
    LlmError,
    http::{Http, classify},
};

pub fn default_endpoint(provider: ProviderKind) -> Option<&'static str> {
    use ProviderKind::*;
    Some(match provider {
        OpenAiResponses => "https://api.openai.com/v1/responses",
        OpenAiChatCompletions => "https://api.openai.com/v1/chat/completions",
        DeepSeek => "https://api.deepseek.com/chat/completions",
        Qwen => "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions",
        Gemini => {
            "https://generativelanguage.googleapis.com/v1beta/models/{{model}}:streamGenerateContent"
        }
        OpenAiCompatible | Generic => return None,
    })
}

/// Also accept the official base URL. Never rewrite a custom gateway.
pub fn complete_endpoint(provider: ProviderKind, endpoint: &str) -> &str {
    let endpoint = endpoint.trim();
    let Some(default) = default_endpoint(provider) else {
        return endpoint;
    };
    let base = endpoint.trim_end_matches('/');
    if provider == ProviderKind::DeepSeek && base == "https://api.deepseek.com/v1" {
        return "https://api.deepseek.com/v1/chat/completions";
    }
    if default.strip_prefix(base).is_some_and(|suffix| {
        matches!(
            suffix,
            "/v1/responses"
                | "/responses"
                | "/v1/chat/completions"
                | "/chat/completions"
                | "/compatible-mode/v1/chat/completions"
                | "/v1beta/models/{{model}}:streamGenerateContent"
                | "/models/{{model}}:streamGenerateContent"
        )
    }) {
        default
    } else {
        endpoint
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    OpenAi,
    Gemini,
    DashScope,
}

fn list_url(provider: ProviderKind, endpoint: &str) -> Result<(Url, Format), LlmError> {
    let mut url = Url::parse(complete_endpoint(provider, endpoint))
        .map_err(|_| LlmError::InvalidConfig("请填写有效的 HTTP 端点".into()))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(LlmError::InvalidConfig(
            "请使用不含账号密码的 HTTP 或 HTTPS 地址".into(),
        ));
    }
    let path = url.path().trim_end_matches('/');
    let format = if provider == ProviderKind::Gemini {
        let prefix = path
            .split_once("/models/")
            .map(|(base, _)| base)
            .or_else(|| path.strip_suffix("/models"))
            .unwrap_or(path);
        url.set_path(&format!("{prefix}/models"));
        Format::Gemini
    } else if provider == ProviderKind::Qwen
        && url.host_str().is_some_and(|host| {
            host.ends_with(".maas.aliyuncs.com")
                || matches!(
                    host,
                    "dashscope.aliyuncs.com"
                        | "dashscope-intl.aliyuncs.com"
                        | "dashscope-us.aliyuncs.com"
                )
        })
        && path.starts_with("/compatible-mode/v1/")
    {
        url.set_path("/api/v1/models");
        Format::DashScope
    } else {
        let base = ["/chat/completions", "/responses", "/completions", "/models"]
            .into_iter()
            .find_map(|suffix| path.strip_suffix(suffix))
            .unwrap_or(path);
        url.set_path(&format!("{base}/models"));
        Format::OpenAi
    };
    url.set_fragment(None);
    Ok((url, format))
}

async fn page(
    client: &Client,
    url: Url,
    format: Format,
    key: Option<&str>,
) -> Result<Value, LlmError> {
    let mut request = client.get(url);
    if let Some(key) = key {
        request = if format == Format::Gemini {
            request.header("x-goog-api-key", key)
        } else {
            request.bearer_auth(key)
        };
    }
    let mut res = request.send().await.map_err(classify)?;
    if !res.status().is_success() {
        return Err(LlmError::HttpStatus(res.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(classify)? {
        if body.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(LlmError::Protocol("模型列表响应过大".into()));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| LlmError::Parse("上游未返回 JSON 模型列表".into()))
}

/// Only contact the configured host. Pagination tokens are data, never URLs.
pub async fn list_models(
    provider: ProviderKind,
    endpoint: &str,
    compat: &HttpCompatConfig,
    key: Option<&str>,
) -> Result<Vec<String>, LlmError> {
    let (mut url, format) = list_url(provider, endpoint)?;
    let mut key = key.map(str::trim).filter(|k| !k.is_empty());
    if url.query().is_some() {
        let pairs = url.query_pairs().into_owned().collect::<Vec<_>>();
        url.set_query(None);
        for (name, mut value) in pairs {
            if format == Format::Gemini && matches!(name.as_str(), "alt" | "pageToken" | "pageSize")
            {
                continue;
            }
            if value.contains("{{api_key}}") {
                value = value.replace(
                    "{{api_key}}",
                    key.take()
                        .ok_or_else(|| LlmError::MissingConfig("API Key".into()))?,
                );
            }
            url.query_pairs_mut().append_pair(&name, &value);
        }
    }
    read_catalog(url, format, compat, key).await
}

async fn read_catalog(
    url: Url,
    format: Format,
    compat: &HttpCompatConfig,
    key: Option<&str>,
) -> Result<Vec<String>, LlmError> {
    let http = Http::default();
    let mut client = http.build(compat, compat.version)?;
    let mut fallback = compat.version == HttpVersionPolicy::Auto && compat.fallback_to_http1_1;
    let mut ids = BTreeSet::new();
    let mut token = None::<String>;
    let mut seen = 0;
    let timeout = Duration::from_millis(compat.first_byte_timeout_ms);
    for number in 1..=100 {
        let mut next = url.clone();
        match format {
            Format::DashScope => {
                next.query_pairs_mut()
                    .append_pair("capabilities", "TG")
                    .append_pair("page_size", "50")
                    .append_pair("page_no", &number.to_string());
            }
            Format::Gemini => {
                next.query_pairs_mut().append_pair("pageSize", "100");
                if let Some(t) = token.take() {
                    next.query_pairs_mut().append_pair("pageToken", &t);
                }
            }
            Format::OpenAi => {}
        }
        let data = tokio::time::timeout(timeout, async {
            match page(&client, next.clone(), format, key).await {
                Err(LlmError::Http2(_)) if fallback => {
                    fallback = false;
                    client = http.build(compat, HttpVersionPolicy::ForceHttp1_1)?;
                    page(&client, next, format, key).await
                }
                result => result,
            }
        })
        .await
        .map_err(|_| LlmError::Timeout("模型列表"))??;
        let rows = data
            .get("data")
            .or_else(|| data.get("models"))
            .or_else(|| data.pointer("/output/models"))
            .unwrap_or(&data)
            .as_array()
            .ok_or_else(|| LlmError::Parse("上游未返回模型列表".into()))?;
        seen += rows.len();
        for row in rows {
            if let Some(methods) = row["supportedGenerationMethods"].as_array()
                && !methods
                    .iter()
                    .any(|m| m == "generateContent" || m == "streamGenerateContent")
            {
                continue;
            }
            if let Some(id) = row
                .as_str()
                .or_else(|| row["id"].as_str())
                .or_else(|| row["model"].as_str())
                .or_else(|| row["name"].as_str())
            {
                let id = id.trim();
                let id = if format == Format::Gemini {
                    id.strip_prefix("models/").unwrap_or(id)
                } else {
                    id
                };
                if !id.is_empty() {
                    ids.insert(id.to_string());
                }
            }
        }
        if format == Format::Gemini {
            token = data["nextPageToken"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        let more = format == Format::DashScope
            && !rows.is_empty()
            && data["output"]["total"]
                .as_u64()
                .is_some_and(|total| total > seen as u64);
        if token.is_none() && !more {
            if ids.is_empty() {
                return Err(LlmError::Protocol(
                    "未找到可用模型，可手动填写模型 ID".into(),
                ));
            }
            return Ok(ids.into_iter().collect());
        }
    }
    Err(LlmError::Protocol("模型列表分页过多".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProviderKind::*;

    #[test]
    fn provider_list_addresses() {
        for (provider, expected, format) in [
            (
                OpenAiResponses,
                "https://api.openai.com/v1/models",
                Format::OpenAi,
            ),
            (
                OpenAiChatCompletions,
                "https://api.openai.com/v1/models",
                Format::OpenAi,
            ),
            (DeepSeek, "https://api.deepseek.com/models", Format::OpenAi),
            (
                Gemini,
                "https://generativelanguage.googleapis.com/v1beta/models",
                Format::Gemini,
            ),
            (
                Qwen,
                "https://dashscope.aliyuncs.com/api/v1/models",
                Format::DashScope,
            ),
        ] {
            let (url, actual) = list_url(provider, default_endpoint(provider).unwrap()).unwrap();
            assert_eq!(url.as_str(), expected);
            assert_eq!(actual, format);
        }
        let custom = "https://gateway.invalid/compatible-mode/v1/chat/completions";
        assert_eq!(complete_endpoint(Qwen, custom), custom);
        assert_eq!(list_url(Qwen, custom).unwrap().1, Format::OpenAi);
        assert_eq!(
            complete_endpoint(DeepSeek, "https://api.deepseek.com/v1/"),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert!(default_endpoint(Generic).is_none());
        assert!(default_endpoint(OpenAiCompatible).is_none());
    }

    #[tokio::test]
    async fn dashscope_reads_all_text_pages() {
        use tokio::{
            io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!(
            "http://{}/api/v1/models",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let serve = async {
            for page in 1..=2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut headers = String::new();
                let mut reader = BufReader::new(&mut stream);
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
                }
                assert!(headers.starts_with(&format!(
                    "GET /api/v1/models?capabilities=TG&page_size=50&page_no={page} "
                )));
                let data = serde_json::json!({"output":{"total":2,"models":[{"model":format!("qwen-{page}"),"name":"display"}]}}).to_string();
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
                    data.len()
                );
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
        };
        let compat = HttpCompatConfig::default();
        let (_, result) = tokio::time::timeout(Duration::from_secs(6), async {
            tokio::join!(serve, read_catalog(url, Format::DashScope, &compat, None))
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap(), ["qwen-1", "qwen-2"]);
    }
}

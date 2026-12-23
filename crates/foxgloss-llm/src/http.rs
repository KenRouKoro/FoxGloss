use std::{collections::HashMap, error::Error, time::Duration};

use eventsource_stream::{EventStreamError, Eventsource};
use foxgloss_core::{
    config::ProviderKind,
    transport::{HttpCompatConfig, HttpVersionPolicy},
};
use futures_util::StreamExt;
use reqwest::{Certificate, Client, Version, header::ACCEPT};
use tokio::{
    sync::Mutex,
    time::{Instant, timeout_at},
};

use crate::{
    LlmError,
    frame::{Decoder, Usage},
    output::Output,
    request::Request,
};

#[derive(Default)]
pub(crate) struct Http {
    clients: Mutex<HashMap<String, Client>>,
    pub root: Option<Certificate>,
}

impl Http {
    pub(super) fn build(
        &self,
        compat: &HttpCompatConfig,
        version: HttpVersionPolicy,
    ) -> Result<Client, LlmError> {
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_millis(compat.connect_timeout_ms))
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none());
        builder = match version {
            HttpVersionPolicy::Auto => builder,
            HttpVersionPolicy::ForceHttp1_1 => builder.http1_only(),
            HttpVersionPolicy::Http2Only => builder.http2_prior_knowledge(),
        };
        if let Some(proxy) = &compat.proxy_url {
            builder = builder.proxy(
                reqwest::Proxy::all(proxy)
                    .map_err(|_| LlmError::InvalidConfig("代理地址无效".into()))?,
            );
        }
        if let Some(cert) = &self.root {
            builder = builder.add_root_certificate(cert.clone());
        }
        builder.build().map_err(classify)
    }

    pub async fn run(&self, req: &Request<'_>, out: &mut Output<'_>) -> Result<Usage, LlmError> {
        let model = req.profile;
        let compat = &model.transport.http_compat;
        let client = {
            let mut cache = self.clients.lock().await;
            if let Some(c) = cache.get(&model.id) {
                c.clone()
            } else {
                let c = self.build(compat, compat.version)?;
                cache.insert(model.id.clone(), c.clone());
                c
            }
        };
        match send(&client, req, out).await {
            Err(LlmError::Http2(_))
                if compat.version == HttpVersionPolicy::Auto && compat.fallback_to_http1_1 =>
            {
                let client = self.build(compat, HttpVersionPolicy::ForceHttp1_1)?;
                self.clients
                    .lock()
                    .await
                    .insert(model.id.clone(), client.clone());
                out.rewind();
                send(&client, req, out).await
            }
            other => other,
        }
    }
}

pub(super) fn classify(err: reqwest::Error) -> LlmError {
    let err = err.without_url();
    let mut cause = err.source();
    while let Some(e) = cause {
        if let Some(h2) = e.downcast_ref::<h2::Error>() {
            return LlmError::Http2(h2.to_string());
        }
        cause = e.source();
    }
    if err.is_builder() {
        LlmError::InvalidConfig(err.to_string())
    } else if err.is_timeout() {
        LlmError::Timeout("HTTP 连接")
    } else {
        LlmError::Network(err.to_string())
    }
}

async fn send(client: &Client, req: &Request<'_>, out: &mut Output<'_>) -> Result<Usage, LlmError> {
    let transport = &req.profile.transport;
    let compat = &transport.http_compat;
    let endpoint = transport
        .http_endpoint
        .as_deref()
        .ok_or_else(|| LlmError::MissingConfig("HTTP 地址".into()))?;
    let provider = req.profile.provider;
    let endpoint = crate::catalog::complete_endpoint(provider, endpoint);
    let mut url = reqwest::Url::parse(&req.endpoint(endpoint)?)
        .map_err(|e| LlmError::InvalidConfig(format!("HTTP 地址无效，{e}")))?;
    if provider == ProviderKind::Gemini && !url.query_pairs().any(|(name, _)| name == "alt") {
        url.query_pairs_mut().append_pair("alt", "sse");
    }
    let mut request = client
        .post(url)
        .header(ACCEPT, "text/event-stream")
        .json(&req.http_body());
    if let Some(key) = req.key
        && !endpoint.contains("{{api_key}}")
    {
        request = if provider == ProviderKind::Gemini {
            request.header("x-goog-api-key", key)
        } else {
            request.bearer_auth(key)
        };
    }
    let deadline = Instant::now() + Duration::from_millis(compat.first_byte_timeout_ms);
    let response = timeout_at(deadline, request.send())
        .await
        .map_err(|_| LlmError::Timeout("HTTP 响应"))?
        .map_err(classify)?;
    if !response.status().is_success() {
        return Err(LlmError::HttpStatus(response.status().as_u16()));
    }
    let version = response.version();
    let name = match version {
        Version::HTTP_2 => "http2_sse",
        Version::HTTP_11 if compat.version != HttpVersionPolicy::Http2Only => "http1_sse",
        _ => return Err(LlmError::Protocol(format!("服务器返回了 {version:?}"))),
    };
    let mut events = response.bytes_stream().eventsource();
    let mut decoder = Decoder::default();
    let mut first = true;
    loop {
        let next = if first {
            timeout_at(deadline, events.next())
                .await
                .map_err(|_| LlmError::Timeout("首个 SSE 事件"))?
        } else {
            events.next().await
        };
        let event = match next {
            Some(Ok(event)) => event,
            Some(Err(EventStreamError::Transport(err))) => {
                return Err(if version == Version::HTTP_2 {
                    LlmError::Http2(err.without_url().to_string())
                } else {
                    classify(err)
                });
            }
            Some(Err(err)) => return Err(LlmError::Parse(err.to_string())),
            None if decoder.chat_finished => break,
            None => return Err(LlmError::Protocol("SSE 在结束事件前断开".into())),
        };
        if first {
            out.start(name).await?;
            first = false;
        }
        if event.data.trim() == "[DONE]" {
            break;
        }
        let data = serde_json::from_str(&event.data)?;
        let frame = decoder.sse(provider, &event.event, &data)?;
        let done = frame.done;
        out.accept(frame, req.expose).await?;
        if done {
            break;
        }
    }
    Ok(decoder.usage)
}

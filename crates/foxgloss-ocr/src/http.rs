use std::{
    error::Error,
    sync::{Arc, OnceLock},
    time::Duration,
};

use foxgloss_core::{
    secrets::{SecretError, SecretStore},
    transport::{HttpCompatConfig, HttpVersionPolicy},
};
use reqwest::{Client, Proxy, RequestBuilder, Url, Version};
use serde_json::Value;

use crate::{CancellationToken, OcrError, OcrUnavailableReason};

pub(crate) struct Credentials {
    pub store: Arc<dyn SecretStore>,
    pub secret_ref: Option<String>,
}

impl Credentials {
    pub fn read(&self) -> Result<Option<String>, OcrUnavailableReason> {
        self.secret_ref
            .as_ref()
            .map(|name| {
                self.store.get(name).map_err(|e| {
                    OcrUnavailableReason::MissingSecret(match e {
                        SecretError::NotFound => name.clone(),
                        other => format!("{name} ({other})"),
                    })
                })
            })
            .transpose()
    }
}

pub(crate) fn endpoint(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|e| format!("OCR 地址无效，{e}"))?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err("OCR 地址只支持 HTTP 和 HTTPS".into());
    }
    Ok(url)
}

pub(crate) fn with_query_key(url: &Url, key: &str) -> Url {
    let mut target = url.clone();
    if url.query_pairs().any(|(_, v)| v.contains("{{api_key}}")) {
        target.query_pairs_mut().clear().extend_pairs(
            url.query_pairs()
                .map(|(k, v)| (k, v.replace("{{api_key}}", key))),
        );
    }
    target
}

pub(crate) struct Http {
    config: HttpCompatConfig,
    client: Client,
    http1: OnceLock<Client>,
}

fn client(config: &HttpCompatConfig, version: HttpVersionPolicy) -> Result<Client, String> {
    let mut builder = Client::builder()
        .connect_timeout(Duration::from_millis(config.connect_timeout_ms))
        .read_timeout(Duration::from_millis(config.first_byte_timeout_ms))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never());
    if let Some(url) = &config.proxy_url {
        builder = builder
            .proxy(Proxy::all(url).map_err(|e| format!("代理配置无效，{}", e.without_url()))?);
    }
    match version {
        HttpVersionPolicy::Auto => builder,
        HttpVersionPolicy::ForceHttp1_1 => builder.http1_only(),
        HttpVersionPolicy::Http2Only => builder.http2_prior_knowledge(),
    }
    .build()
    .map_err(|e| e.without_url().to_string())
}

fn is_h2_error(mut error: &(dyn Error + 'static)) -> bool {
    loop {
        if error.is::<h2::Error>() {
            return true;
        }
        match error.source() {
            Some(source) => error = source,
            None => return false,
        }
    }
}

impl Http {
    pub fn new(config: &HttpCompatConfig) -> Result<Self, String> {
        Ok(Self {
            config: config.clone(),
            client: client(config, config.version)?,
            http1: OnceLock::new(),
        })
    }

    /// 每次尝试都重新生成请求体，multipart 数据流只能读取一次。
    pub async fn json(
        &self,
        cancel: CancellationToken,
        request: impl Fn(&Client) -> Result<RequestBuilder, OcrError>,
    ) -> Result<Value, OcrError> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(OcrError::Cancelled),
            result = self.send(request) => result,
        }
    }

    async fn send(
        &self,
        request: impl Fn(&Client) -> Result<RequestBuilder, OcrError>,
    ) -> Result<Value, OcrError> {
        let mut http1 = self.http1.get();
        loop {
            let builder = request(http1.unwrap_or(&self.client))?;
            let timeout = Duration::from_millis(self.config.first_byte_timeout_ms);
            let response = tokio::time::timeout(timeout, builder.send())
                .await
                .map_err(|_| {
                    OcrError::RequestFailed(format!("等待响应头超过 {} 毫秒", timeout.as_millis()))
                })?;
            let (error, h2) = match response {
                Ok(response) => {
                    if !response.status().is_success() {
                        return Err(OcrError::RequestFailed(format!(
                            "HTTP {}",
                            response.status()
                        )));
                    }
                    let h2 = response.version() == Version::HTTP_2;
                    match response.bytes().await {
                        Ok(body) => {
                            return serde_json::from_slice(&body)
                                .map_err(|e| OcrError::InvalidResponse(e.to_string()));
                        }
                        Err(e) => (e, h2),
                    }
                }
                Err(e) => {
                    let h2 = is_h2_error(&e);
                    (e, h2)
                }
            };
            if !h2
                || http1.is_some()
                || self.config.version != HttpVersionPolicy::Auto
                || !self.config.fallback_to_http1_1
            {
                let error = error.without_url();
                let message = match error.source() {
                    Some(cause) => format!("{error} ({cause})"),
                    None => error.to_string(),
                };
                return Err(OcrError::RequestFailed(message));
            }
            let retry = client(&self.config, HttpVersionPolicy::ForceHttp1_1)
                .map_err(OcrError::InvalidConfig)?;
            http1 = Some(self.http1.get_or_init(|| retry));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    async fn reset_stream(listener: &TcpListener) {
        let (stream, _) = listener.accept().await.unwrap();
        let mut conn = h2::server::handshake(stream).await.unwrap();
        let (request, mut reply) = conn.accept().await.unwrap().unwrap();
        assert_eq!(request.uri().path(), "/ocr");
        reply.send_reset(h2::Reason::INTERNAL_ERROR);
        // 驱动连接，把 RST_STREAM 帧发给客户端。
        conn.graceful_shutdown();
        assert!(conn.accept().await.is_none());
    }

    #[tokio::test]
    async fn http2_stream_reset_retries_once_and_remembers_http11() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let config = HttpCompatConfig::default();
        // 用明文 HTTP/2 建立首条连接，测试无需安装 TLS 证书。
        let http = Http {
            client: client(&config, HttpVersionPolicy::Http2Only).unwrap(),
            config,
            http1: OnceLock::new(),
        };
        let server = tokio::spawn(async move {
            reset_stream(&listener).await;
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = vec![];
                while !buf.ends_with(b"\r\n\r\n") {
                    buf.push(stream.read_u8().await.unwrap());
                }
                assert!(buf.starts_with(b"POST /ocr HTTP/1.1\r\n"));
                let mut payload = [0; 5];
                stream.read_exact(&mut payload).await.unwrap();
                assert_eq!(&payload, b"image");
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .await
                    .unwrap();
            }
        });
        for _ in 0..2 {
            let data = http
                .json(CancellationToken::new(), |c| {
                    Ok(c.post(format!("http://{addr}/ocr")).body("image"))
                })
                .await
                .unwrap();
            assert_eq!(data, serde_json::json!({}));
        }
        server.await.unwrap();
    }

    #[tokio::test]
    async fn no_http11_retry_when_disabled_or_http2_only() {
        for version in [HttpVersionPolicy::Auto, HttpVersionPolicy::Http2Only] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let mut http = Http::new(&HttpCompatConfig {
                version: HttpVersionPolicy::Http2Only,
                ..Default::default()
            })
            .unwrap();
            http.config.version = version;
            http.config.fallback_to_http1_1 = version == HttpVersionPolicy::Http2Only;
            let server = tokio::spawn(async move { reset_stream(&listener).await });
            let result = http
                .json(CancellationToken::new(), |c| {
                    Ok(c.post(format!("http://{addr}/ocr")))
                })
                .await;
            assert!(matches!(result, Err(OcrError::RequestFailed(_))));
            assert!(http.http1.get().is_none());
            server.await.unwrap();
        }
    }
}

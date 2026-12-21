use std::{
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    time::Duration,
};

use foxgloss_core::transport::{WebSocketConfig, WsProtocolPreset};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::TcpStream,
    sync::Mutex,
    task::JoinHandle,
    time::{Instant, sleep, timeout, timeout_at},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{
        Error as WsError, Message,
        client::IntoClientRequest,
        http::{
            HeaderName, HeaderValue,
            header::{AUTHORIZATION, SEC_WEBSOCKET_PROTOCOL},
        },
    },
};

use tokio_util::sync::{CancellationToken, DropGuard};

use crate::{
    LlmError,
    frame::{Decoder, Usage, WsFrameCodec},
    output::Output,
    request::Request,
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Idle {
    take: DropGuard,
    task: JoinHandle<Result<Option<Socket>, LlmError>>,
    response_id: Option<String>,
    warmed: bool,
}

#[derive(Default)]
pub(crate) struct Pool {
    idle: Mutex<HashMap<(String, u64), Vec<Idle>>>,
    hasher: RandomState,
}

impl Pool {
    async fn acquire(
        &self,
        req: &Request<'_>,
        ws: &WebSocketConfig,
    ) -> Result<(Socket, Option<String>), LlmError> {
        let key = self.key(req);
        let idle = {
            let mut pool = self.idle.lock().await;
            let sockets = pool.entry(key).or_default();
            req.prompt
                .previous
                .and_then(|id| {
                    sockets
                        .iter()
                        .position(|s| s.response_id.as_deref() == Some(id))
                })
                .map(|i| sockets.swap_remove(i))
                .or_else(|| sockets.pop())
        };
        if let Some(idle) = idle {
            // 若定时器先结束，任务会返回断开原因或 None。
            drop(idle.take);
            if let Some(socket) = idle
                .task
                .await
                .map_err(|e| LlmError::Network(e.to_string()))??
            {
                return Ok((socket, if idle.warmed { idle.response_id } else { None }));
            }
        }
        Ok((connect(req, ws).await?, None))
    }

    fn key(&self, req: &Request<'_>) -> (String, u64) {
        (
            req.profile.id.clone(),
            self.hasher.hash_one((req.model, &req.key)),
        )
    }

    async fn park(
        &self,
        req: &Request<'_>,
        ws: &WebSocketConfig,
        socket: Socket,
        response_id: Option<String>,
        warmed: bool,
        codec: WsFrameCodec,
    ) {
        let take = CancellationToken::new();
        let task = tokio::spawn(keep_alive(
            socket,
            take.clone(),
            ws.heartbeat_interval_secs,
            ws.idle_disconnect_secs,
            codec,
        ));
        self.idle
            .lock()
            .await
            .entry(self.key(req))
            .or_default()
            .push(Idle {
                take: take.drop_guard(),
                task,
                response_id,
                warmed,
            });
    }

    pub async fn run(
        &self,
        req: &Request<'_>,
        mut output: Option<&mut Output<'_>>,
    ) -> Result<Usage, LlmError> {
        let transport = &req.profile.transport;
        let ws = transport
            .ws
            .as_ref()
            .ok_or_else(|| LlmError::MissingConfig("WebSocket 配置".into()))?;
        let codec = WsFrameCodec::new(&ws.protocol_preset)?;
        let warmup = output.is_none();
        let (mut socket, warm_id) = self.acquire(req, ws).await?;
        let payload = match &ws.protocol_preset {
            WsProtocolPreset::OpenAiResponses { store } => {
                Some(req.response_create(*store, warmup, warm_id.as_deref()))
            }
            WsProtocolPreset::GenericJson {
                request_template, ..
            } if !warmup => Some(req.render(request_template, true)?),
            WsProtocolPreset::GenericJson { .. } => None,
        };
        let mut decoder = Decoder::default();
        if let Some(payload) = payload {
            send(&mut socket, payload).await?;
            if let Some(out) = &output {
                out.start("ws").await?;
            }
            let wait = Duration::from_millis(transport.http_compat.first_byte_timeout_ms);
            let mut data = timeout(wait, read(&mut socket, ws.heartbeat_interval_secs))
                .await
                .map_err(|_| LlmError::Timeout("首个 WebSocket 响应"))??;
            loop {
                let frame = codec.decode(&mut decoder, &data)?;
                let done = frame.done;
                if let Some(out) = &mut output {
                    out.accept(frame, req.expose).await?;
                }
                if done {
                    break;
                }
                data = read(&mut socket, ws.heartbeat_interval_secs).await?;
            }
        }

        self.park(req, ws, socket, decoder.usage.id.clone(), warmup, codec)
            .await;
        Ok(decoder.usage)
    }

    // 多条 response.create 在同一连接上交错返回，各流分别记录首帧期限和用量。
    pub async fn multiplex(
        &self,
        ws: &WebSocketConfig,
        store: bool,
        jobs: &mut [(Request<'_>, Output<'_>)],
        limit: usize,
    ) -> Result<Vec<Usage>, LlmError> {
        let (mut socket, warm_id) = self.acquire(&jobs[0].0, ws).await?;
        let wait = Duration::from_millis(
            jobs[0]
                .0
                .profile
                .transport
                .http_compat
                .first_byte_timeout_ms,
        );
        let mut queued = jobs.iter_mut().enumerate();
        let mut active = HashMap::new();
        let mut usage = Vec::new();
        loop {
            while active.len() < limit
                && let Some((i, (req, out))) = queued.next()
            {
                let id = format!("{}-{i}", req.prompt.id);
                let mut body = req.response_create(store, false, warm_id.as_deref());
                body["stream_id"] = json!(id);
                send(&mut socket, body).await?;
                out.start("ws").await?;
                active.insert(
                    id,
                    (
                        out,
                        req.expose,
                        Decoder::default(),
                        Some(Instant::now() + wait),
                    ),
                );
            }
            if active.is_empty() {
                break;
            }
            let next = read(&mut socket, ws.heartbeat_interval_secs);
            let data = if let Some(deadline) = active.values().filter_map(|v| v.3).min() {
                timeout_at(deadline, next)
                    .await
                    .map_err(|_| LlmError::Timeout("分块首帧"))??
            } else {
                next.await?
            };
            let id = data["stream_id"]
                .as_str()
                .ok_or_else(|| LlmError::Protocol("并发响应缺少 stream_id".into()))?;
            let (out, expose, decoder, deadline) = active
                .get_mut(id)
                .ok_or_else(|| LlmError::Protocol(format!("未知 stream_id {id}")))?;
            *deadline = None;
            let frame = decoder.responses("", &data)?;
            let done = frame.done;
            out.accept(frame, *expose).await?;
            if done {
                out.finish().await?;
                usage.push(std::mem::take(&mut decoder.usage));
                active.remove(id);
            }
        }
        self.park(&jobs[0].0, ws, socket, None, false, WsFrameCodec::Responses)
            .await;
        Ok(usage)
    }
}

fn header(value: &str) -> Result<HeaderValue, LlmError> {
    HeaderValue::from_str(value).map_err(|e| LlmError::InvalidConfig(e.to_string()))
}

async fn connect(req: &Request<'_>, ws: &WebSocketConfig) -> Result<Socket, LlmError> {
    let mut request = req
        .endpoint(&ws.endpoint)?
        .into_client_request()
        .map_err(|e| LlmError::InvalidConfig(e.to_string()))?;
    let headers = request.headers_mut();
    if matches!(ws.protocol_preset, WsProtocolPreset::OpenAiResponses { .. })
        && let Some(key) = &req.key
        && !ws.endpoint.contains("{{api_key}}")
    {
        let mut auth = header(&format!("Bearer {key}"))?;
        auth.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth);
    }
    for (name, value) in &ws.extra_headers {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|e| LlmError::InvalidConfig(e.to_string()))?;
        let value = if value.contains("{{api_key}}") {
            let mut auth = header(&value.replace("{{api_key}}", req.api_key()?))?;
            auth.set_sensitive(true);
            auth
        } else {
            header(value)?
        };
        headers.insert(name, value);
    }
    if !ws.subprotocols.is_empty() {
        headers.insert(SEC_WEBSOCKET_PROTOCOL, header(&ws.subprotocols.join(", "))?);
    }
    let wait = Duration::from_millis(req.profile.transport.http_compat.connect_timeout_ms);
    let (mut socket, _) = timeout(wait, connect_async(request))
        .await
        .map_err(|_| LlmError::WsHandshake("连接超时".into()))?
        .map_err(|err| match err {
            WsError::Url(_) | WsError::HttpFormat(_) => LlmError::InvalidConfig(err.to_string()),
            _ => LlmError::WsHandshake(err.to_string()),
        })?;
    if let WsProtocolPreset::GenericJson {
        handshake_payload: Some(payload),
        ..
    } = &ws.protocol_preset
    {
        send(&mut socket, req.render(payload, true)?).await?;
    }
    Ok(socket)
}

fn wire_error(err: WsError) -> LlmError {
    match err {
        WsError::Io(_) | WsError::ConnectionClosed => LlmError::Network(err.to_string()),
        _ => LlmError::Protocol(err.to_string()),
    }
}

async fn send(socket: &mut Socket, payload: Value) -> Result<(), LlmError> {
    socket
        .send(Message::Text(payload.to_string().into()))
        .await
        .map_err(wire_error)
}

async fn read(socket: &mut Socket, heartbeat: u64) -> Result<Value, LlmError> {
    loop {
        tokio::select! {
            msg = socket.next() => match msg.transpose().map_err(wire_error)? {
                Some(msg @ (Message::Text(_) | Message::Binary(_))) => return Ok(serde_json::from_slice(&msg.into_data())?),
                Some(Message::Ping(_)) => socket.flush().await.map_err(wire_error)?,
                Some(Message::Pong(_) | Message::Frame(_)) => {}
                Some(Message::Close(_)) | None => return Err(LlmError::Protocol("WebSocket 在结束帧前断开".into())),
            },
            _ = sleep(Duration::from_secs(heartbeat)), if heartbeat > 0 => {
                socket.send(Message::Ping(Default::default())).await.map_err(wire_error)?;
            }
        }
    }
}

async fn keep_alive(
    mut socket: Socket,
    take: CancellationToken,
    heartbeat: u64,
    idle: u64,
    codec: WsFrameCodec,
) -> Result<Option<Socket>, LlmError> {
    let expiry = sleep(Duration::from_secs(idle));
    tokio::pin!(expiry);
    loop {
        tokio::select! {
            biased;
            _ = &mut expiry, if idle > 0 => {
                socket.close(None).await.map_err(wire_error)?;
                return Ok(None);
            }
            _ = take.cancelled() => return Ok(Some(socket)),
            msg = socket.next() => match msg.transpose().map_err(wire_error)? {
                Some(Message::Ping(_)) => socket.flush().await.map_err(wire_error)?,
                Some(Message::Close(_)) | None => return Ok(None),
                Some(Message::Pong(_) | Message::Frame(_)) => {}
                Some(msg) => {
                    let data = serde_json::from_slice(&msg.into_data())?;
                    let frame = codec.decode(&mut Decoder::default(), &data)?;
                    // GenericJson 服务可以在初始化帧之后单独确认握手。
                    if frame.done || !frame.parts.is_empty() {
                        return Err(LlmError::Protocol("空闲连接收到了未请求的增量或结束帧".into()));
                    }
                }
            },
            _ = sleep(Duration::from_secs(heartbeat)), if heartbeat > 0 => {
                socket.send(Message::Ping(Default::default())).await.map_err(wire_error)?;
            }
        }
    }
}

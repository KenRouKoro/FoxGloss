use super::*;
use bytes::Bytes;
use foxgloss_core::transport::HttpVersionPolicy;
use rustls::{ServerConfig, pki_types::PrivatePkcs8KeyDer};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::http::Response;

fn tls_engine(
    server: &TcpListener,
    version: HttpVersionPolicy,
    fallback: bool,
) -> (TlsAcceptor, LlmEngine) {
    let key = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let cert = key.cert.der().clone();
    let private = PrivatePkcs8KeyDer::from(key.signing_key.serialize_der());
    let root = reqwest::Certificate::from_der(&cert).unwrap();
    #[expect(
        deprecated,
        reason = "本地 TLS 服务与 reqwest 共用 ring，测试只协商应用层协议"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let mut tls = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], private.into())
        .unwrap();
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let mut cfg = config(server, ProviderKind::OpenAiChatCompletions);
    let transport = &mut cfg.model_profiles[0].transport;
    transport.http_endpoint = Some(format!("https://{}/chat", server.local_addr().unwrap()));
    transport.http_compat.version = version;
    transport.http_compat.fallback_to_http1_1 = fallback;
    (
        TlsAcceptor::from(Arc::new(tls)),
        engine(cfg).with_http_root_certificate(root),
    )
}

async fn http1(server: &TcpListener, tls: &TlsAcceptor) {
    let (tcp, _) = server.accept().await.unwrap();
    let mut conn = tls.accept(tcp).await.unwrap();
    assert_ne!(conn.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
    let (headers, _) = read_request(&mut conn).await;
    assert!(headers.starts_with("POST /chat HTTP/1.1\r\n"));
    reply(&mut conn, 200, &completed("存储")).await;
    conn.shutdown().await.unwrap();
}

enum Reply {
    Success,
    Reset,
    Partial,
}

async fn http2(server: &TcpListener, tls: &TlsAcceptor, reply: Reply) {
    let (tcp, _) = server.accept().await.unwrap();
    let conn = tls.accept(tcp).await.unwrap();
    assert_eq!(conn.get_ref().1.alpn_protocol(), Some(b"h2".as_slice()));
    let mut conn = h2::server::handshake(conn).await.unwrap();
    let (request, mut respond) = conn.accept().await.unwrap().unwrap();
    assert_eq!(request.uri().path(), "/chat");
    tokio::spawn(async move { std::future::poll_fn(|cx| conn.poll_closed(cx)).await });
    let mut body = request.into_body();
    while let Some(bytes) = body.data().await {
        bytes.unwrap();
    }
    if matches!(reply, Reply::Reset) {
        respond.send_reset(h2::Reason::PROTOCOL_ERROR);
        return;
    }
    let head = Response::builder()
        .header("content-type", "text/event-stream")
        .body(())
        .unwrap();
    let mut stream = respond.send_response(head, false).unwrap();
    if matches!(reply, Reply::Partial) {
        stream.send_data(Bytes::from(chat("存")), false).unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        stream.send_reset(h2::Reason::INTERNAL_ERROR);
    } else {
        stream
            .send_data(Bytes::from(completed("存储")), true)
            .unwrap();
    }
}

#[tokio::test]
async fn http1_forced_even_when_server_prefers_h2() {
    let server = listen().await;
    let (tls, engine) = tls_engine(&server, HttpVersionPolicy::ForceHttp1_1, true);
    let (_, events) = timeout(LIMIT, async {
        tokio::join!(http1(&server, &tls), translate(&engine, single()))
    })
    .await
    .unwrap();
    assert!(matches!(&events[0],Event::Started{transport_used,..} if transport_used=="http1_sse"));
}

#[tokio::test]
async fn negotiated_http2_and_explicit_http2() {
    for version in [HttpVersionPolicy::Auto, HttpVersionPolicy::Http2Only] {
        let server = listen().await;
        let (tls, engine) = tls_engine(&server, version, true);
        let (_, events) = timeout(LIMIT, async {
            tokio::join!(
                http2(&server, &tls, Reply::Success),
                translate(&engine, single())
            )
        })
        .await
        .unwrap();
        assert!(
            matches!(&events[0],Event::Started{transport_used,..} if transport_used=="http2_sse")
        );
    }
}

#[tokio::test]
async fn reset_retries_without_duplicate_text_and_remembers_http1() {
    for reply in [Reply::Reset, Reply::Partial] {
        let server = listen().await;
        let (tls, engine) = tls_engine(&server, HttpVersionPolicy::Auto, true);
        let service = async {
            http2(&server, &tls, reply).await;
            http1(&server, &tls).await;
            http1(&server, &tls).await;
        };
        let run = async {
            for _ in 0..2 {
                let events = translate(&engine, single()).await;
                let last = events
                    .iter()
                    .filter_map(|e| match e {
                        Event::Started { transport_used, .. } => Some(transport_used.as_str()),
                        _ => None,
                    })
                    .next_back();
                assert_eq!(last, Some("http1_sse"));
                let text = events
                    .iter()
                    .filter_map(|e| match e {
                        Event::ItemDelta { delta, .. } => Some(delta.as_str()),
                        _ => None,
                    })
                    .collect::<String>();
                assert_eq!(text, "存储");
            }
        };
        timeout(LIMIT, async { tokio::join!(service, run) })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn reset_without_permission_to_retry_returns_http2_error() {
    for (version, enabled) in [
        (HttpVersionPolicy::Auto, false),
        (HttpVersionPolicy::Http2Only, true),
    ] {
        let server = listen().await;
        let (tls, engine) = tls_engine(&server, version, enabled);
        let (_, (result, _)) = timeout(LIMIT, async {
            tokio::join!(
                http2(&server, &tls, Reply::Reset),
                collect(&engine, single())
            )
        })
        .await
        .unwrap();
        assert!(matches!(result, Err(LlmError::Http2(_))), "{result:?}");
    }
}

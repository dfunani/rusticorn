//! HTTP/3 (QUIC) server — experimental.

use crate::asgi_http::{run_asgi_http, AsgiHttpRequest};
use crate::runtime::LoopContext;
use crate::scheduler::AsyncioScheduler;
use crate::state::ServerState;
use bytes::Buf;
use bytes::Bytes;
use h3_quinn::quinn;
use http::{Response, StatusCode};
use rusticorn_core::config::ServerConfig;
use rusticorn_core::proxy::apply_proxy_headers;
use rusticorn_core::shutdown::ShutdownSignal;
use rusticorn_core::tls::load_quic_tls_config;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::{error, info};

pub async fn serve_http3(
    state: Arc<ServerState>,
    config: ServerConfig,
    scheduler: Arc<AsyncioScheduler>,
    loop_ctx: LoopContext,
    shutdown: ShutdownSignal,
) -> anyhow::Result<()> {
    let quic_port = config
        .quic_port
        .ok_or_else(|| anyhow::anyhow!("quic_port not configured"))?;

    if !config.is_ssl() {
        anyhow::bail!("HTTP/3 requires TLS certificates (--ssl-certfile and --ssl-keyfile)");
    }

    let cert = config.ssl_certfile.as_ref().unwrap();
    let key = config.ssl_keyfile.as_ref().unwrap();
    let ca = config.ssl_ca_certs.as_deref();
    let password = config.ssl_keyfile_password.as_deref();

    let tls = load_quic_tls_config(cert, key, ca, password)?;
    let quic_config = quinn::crypto::rustls::QuicServerConfig::try_from(tls.as_ref().clone())
        .map_err(|e| anyhow::anyhow!("QUIC TLS config: {e}"))?;
    let server_config = quinn::ServerConfig::with_crypto(Arc::new(quic_config));

    let addr: SocketAddr = format!("{}:{}", config.host, quic_port).parse()?;
    let endpoint = quinn::Endpoint::server(server_config, addr)?;
    info!("HTTP/3 listening on udp://{addr}");

    loop {
        if shutdown.is_shutting_down() {
            break;
        }

        let incoming = tokio::select! {
            inc = endpoint.accept() => inc,
            _ = shutdown.notified() => break,
        };

        let Some(incoming) = incoming else {
            continue;
        };

        let state = state.clone();
        let scheduler = scheduler.clone();
        let loop_ctx = loop_ctx.clone();
        let server_addr = addr;
        let proxy_headers = config.proxy_headers;
        let forwarded_allow_ips = config.forwarded_allow_ips.clone();

        tokio::spawn(async move {
            let conn = match incoming.await {
                Ok(c) => c,
                Err(e) => {
                    error!("QUIC handshake error: {e}");
                    return;
                }
            };

            let remote = conn.remote_address();
            let mut h3_conn = match h3::server::Connection::new(h3_quinn::Connection::new(conn)).await
            {
                Ok(c) => c,
                Err(e) => {
                    error!("HTTP/3 connection error: {e}");
                    return;
                }
            };

            loop {
                match h3_conn.accept().await {
                    Ok(Some(resolver)) => {
                        let state = state.clone();
                        let scheduler = scheduler.clone();
                        let loop_ctx = loop_ctx.clone();
                        let forwarded_allow_ips = forwarded_allow_ips.clone();

                        tokio::spawn(async move {
                            if let Err(e) = handle_h3_request(
                                resolver,
                                state,
                                scheduler,
                                loop_ctx,
                                server_addr,
                                Some(remote),
                                proxy_headers,
                                &forwarded_allow_ips,
                            )
                            .await
                            {
                                error!("HTTP/3 request error: {e}");
                            }
                        });
                    }
                    Ok(None) => break,
                    Err(e) => {
                        error!("HTTP/3 accept error: {e}");
                        break;
                    }
                }
            }
        });
    }

    endpoint.wait_idle().await;
    Ok(())
}

async fn handle_h3_request(
    resolver: h3::server::RequestResolver<h3_quinn::Connection, Bytes>,
    state: Arc<ServerState>,
    scheduler: Arc<AsyncioScheduler>,
    loop_ctx: LoopContext,
    server_addr: SocketAddr,
    client_addr: Option<SocketAddr>,
    proxy_headers: bool,
    forwarded_allow_ips: &[String],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (req, mut stream) = resolver.resolve_request().await?;
    let method = req.method().to_string();
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").as_bytes().to_vec();
    let raw_path = req.uri().path().as_bytes().to_vec();

    let mut body = Bytes::new();
    while let Some(mut chunk) = stream.recv_data().await? {
        let data = chunk.copy_to_bytes(chunk.remaining());
        if body.is_empty() {
            body = data;
        } else {
            let mut combined = body.to_vec();
            combined.extend_from_slice(&data);
            body = Bytes::from(combined);
        }
    }

    let header_vec: Vec<(Vec<u8>, Vec<u8>)> = req
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().as_bytes().to_vec(), v.as_bytes().to_vec()))
        .collect();

    let (client, scheme) = apply_proxy_headers(
        req.headers(),
        client_addr,
        "https",
        forwarded_allow_ips,
        proxy_headers,
    );

    let asgi_response = run_asgi_http(
        state,
        scheduler,
        loop_ctx,
        AsgiHttpRequest {
            method,
            path,
            raw_path,
            query,
            http_version: "3".to_string(),
            scheme,
            headers: header_vec,
            body,
            server_addr,
            client_addr: client,
        },
    )
    .await;

    let status =
        StatusCode::from_u16(asgi_response.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = Response::builder().status(status);
    for (k, v) in asgi_response.headers.iter() {
        response = response.header(k, v);
    }
    let response = response.body(())?;

    stream.send_response(response).await?;
    if !asgi_response.body.is_empty() {
        stream.send_data(asgi_response.body).await?;
    }
    stream.finish().await?;

    Ok(())
}

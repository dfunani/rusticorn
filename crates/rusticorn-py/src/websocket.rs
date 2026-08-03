use crate::bridge::{
    build_websocket_scope, create_receive_channel, create_send_channel, header_pairs,
    ReceiveMessage, SendAction,
};
use crate::http_handler::{boxed_full, boxed_response, HttpResponse};
use crate::runtime::LoopContext;
use crate::scheduler::AsyncioScheduler;
use crate::state::ServerState;
use crate::ws_deflate;
use crate::ws_framing::{read_frame, write_frame, RawFrame};
use bytes::{Bytes, BytesMut};
use fastwebsockets::{OpCode, WebSocketError};
use futures_util::{SinkExt, StreamExt};
use http::{header, StatusCode};
use hyper::body::Incoming;
use hyper::upgrade::Upgraded;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use pyo3::prelude::*;
use rusticorn_core::proxy::apply_proxy_headers;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio_tungstenite::tungstenite::protocol::{Message, Role};
use tokio_tungstenite::WebSocketStream;
use tracing::error;

pub async fn handle_websocket_upgrade(
    mut req: Request<Incoming>,
    state: Arc<ServerState>,
    server_addr: SocketAddr,
    client_addr: Option<SocketAddr>,
    loop_ctx: LoopContext,
    scheduler: Arc<AsyncioScheduler>,
) -> Result<HttpResponse, hyper::Error> {
    let upgrade = hyper::upgrade::on(&mut req);
    let uri = req.uri().clone();
    let headers = req.headers().clone();

    let client_offer = headers
        .get(header::SEC_WEBSOCKET_EXTENSIONS)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if !state.config.ws_per_message_deflate && client_offer.contains("permessage-deflate") {
        return Ok(boxed_response(
            Response::builder()
                .status(StatusCode::BAD_REQUEST)
                .body(http_body_util::Full::new(Bytes::from(
                    "WebSocket extension permessage-deflate is disabled",
                )))
                .unwrap(),
        ));
    }

    // RFC7692 deflate path is implemented (ws_deflate + ws_framing) but disabled until
    // validated against all major clients; clients fall back to uncompressed frames.
    let deflate_enabled = false;

    let scheme = if state.config.is_ssl() { "wss" } else { "ws" };

    let (client, scheme_str) = apply_proxy_headers(
        &headers,
        client_addr,
        scheme,
        &state.config.forwarded_allow_ips,
        state.config.proxy_headers,
    );

    let subprotocols: Vec<String> = headers
        .get_all("sec-websocket-protocol")
        .iter()
        .flat_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(',').map(str::trim).map(String::from))
        .collect();

    let query = uri.query().unwrap_or("").as_bytes().to_vec();
    let raw_path = uri.path().as_bytes().to_vec();
    let header_vec = header_pairs(&headers);

    let queue = state.config.ws_max_queue.max(1);
    let (recv, recv_tx) = create_receive_channel(queue, loop_ctx.clone());
    let (send, mut send_rx) = create_send_channel(queue, loop_ctx.clone());

    let app_fut = Python::with_gil(|py| -> PyResult<Py<PyAny>> {
        let scope = build_websocket_scope(
            py,
            uri.path(),
            &raw_path,
            &query,
            &scheme_str,
            &header_vec,
            server_addr,
            client,
            &state.config.root_path,
            subprotocols.clone(),
            Some(state.lifespan.state.clone()),
        )?;
        let recv_obj = Py::new(py, recv)?;
        let send_obj = Py::new(py, send)?;
        Ok(state
            .app
            .bind(py)
            .call1((scope, recv_obj, send_obj))?
            .unbind())
    });

    recv_tx.send(ReceiveMessage::WsConnect).await.ok();

    let mut accepted = false;
    let mut subprotocol: Option<String> = None;
    let mut accept_headers = http::HeaderMap::new();
    let mut deny: Option<(u16, http::HeaderMap, Bytes)> = None;

    let accept_fut = async {
        while let Some(action) = send_rx.recv().await {
            match action {
                SendAction::WsAccept {
                    subprotocol: sp,
                    headers: hdrs,
                } => {
                    accepted = true;
                    subprotocol = sp;
                    accept_headers = hdrs;
                    return;
                }
                SendAction::HttpDeny { status, headers, body } => {
                    deny = Some((status, headers, body));
                    return;
                }
                SendAction::WsClose { .. } => return,
                _ => {}
            }
        }
    };

    if let Ok(coro) = app_fut {
        tokio::spawn(async move {
            let _ = scheduler.run_coroutine(coro).await;
        });
    }

    accept_fut.await;

    if let Some((status, hdrs, body)) = deny {
        let mut builder =
            Response::builder().status(StatusCode::from_u16(status).unwrap_or(StatusCode::FORBIDDEN));
        for (k, v) in hdrs.iter() {
            builder = builder.header(k, v);
        }
        return Ok(boxed_response(
            builder.body(http_body_util::Full::new(body)).unwrap(),
        ));
    }

    if !accepted {
        return Ok(boxed_full(Bytes::from("WebSocket handshake failed")));
    }

    let accept_key = headers
        .get(header::SEC_WEBSOCKET_KEY)
        .and_then(|v| v.to_str().ok())
        .map(|key| tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes()));

    let mut response = Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, "websocket");

    if let Some(key) = accept_key {
        response = response.header(header::SEC_WEBSOCKET_ACCEPT, key);
    }

    if let Some(sp) = subprotocol {
        if let Ok(val) = http::HeaderValue::from_str(&sp) {
            response = response.header(header::SEC_WEBSOCKET_PROTOCOL, val);
        }
    }

    for (k, v) in accept_headers.iter() {
        response = response.header(k, v);
    }

    if deflate_enabled {
        if let Some(ext) = ws_deflate::negotiate_response(client_offer, true) {
            if let Ok(val) = http::HeaderValue::from_str(&ext) {
                response = response.header(header::SEC_WEBSOCKET_EXTENSIONS, val);
            }
        }
    }

    let ws_max = state.config.ws_max_size;
    let ws_ping_interval = state.config.ws_ping_interval;
    let ws_ping_timeout = state.config.ws_ping_timeout;

    tokio::spawn(async move {
        match upgrade.await {
            Ok(upgraded) => {
                let result = if deflate_enabled {
                    run_deflate_session(
                        upgraded,
                        recv_tx,
                        send_rx,
                        ws_max,
                        ws_ping_interval,
                        ws_ping_timeout,
                    )
                    .await
                    .map_err(|e| e.to_string())
                } else {
                    run_plain_session(
                        upgraded,
                        recv_tx,
                        send_rx,
                        ws_max,
                        ws_ping_interval,
                        ws_ping_timeout,
                    )
                    .await
                    .map_err(|e| e.to_string())
                };
                if let Err(e) = result {
                    error!("websocket session error: {e}");
                }
            }
            Err(e) => error!("websocket upgrade error: {e}"),
        }
    });

    Ok(boxed_response(
        response
            .body(http_body_util::Full::new(Bytes::new()))
            .unwrap(),
    ))
}

async fn run_plain_session(
    upgraded: Upgraded,
    recv_tx: tokio::sync::mpsc::Sender<ReceiveMessage>,
    mut send_rx: tokio::sync::mpsc::Receiver<SendAction>,
    max_size: usize,
    ping_interval: Option<f64>,
    ping_timeout: Option<f64>,
) -> Result<(), tokio_tungstenite::tungstenite::Error> {
    use std::time::Duration;

    let io = TokioIo::new(upgraded);
    let mut ws = WebSocketStream::from_raw_socket(io, Role::Server, None).await;
    let mut last_activity = tokio::time::Instant::now();
    let mut ping_timer = ping_interval.map(|secs| {
        tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs_f64(secs),
            Duration::from_secs_f64(secs),
        )
    });

    loop {
        tokio::select! {
            _ = async {
                if let Some(timer) = &mut ping_timer {
                    timer.tick().await;
                }
            }, if ping_timer.is_some() => {
                if let Some(timeout) = ping_timeout {
                    if last_activity.elapsed() > Duration::from_secs_f64(timeout) {
                        break;
                    }
                }
                if ws.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            msg = ws.next() => {
                match msg {
                    Some(Ok(Message::Close(_))) => {
                        let _ = recv_tx.send(ReceiveMessage::WsDisconnect {
                            code: 1000,
                            reason: String::new(),
                        }).await;
                        break;
                    }
                    Some(Ok(Message::Text(text))) => {
                        last_activity = tokio::time::Instant::now();
                        if text.len() > max_size { break; }
                        let _ = recv_tx.send(ReceiveMessage::WsReceive {
                            bytes: None,
                            text: Some(text.to_string()),
                        }).await;
                    }
                    Some(Ok(Message::Binary(data))) => {
                        last_activity = tokio::time::Instant::now();
                        if data.len() > max_size { break; }
                        let _ = recv_tx.send(ReceiveMessage::WsReceive {
                            bytes: Some(Bytes::copy_from_slice(&data)),
                            text: None,
                        }).await;
                    }
                    Some(Ok(Message::Ping(_))) | Some(Ok(Message::Pong(_))) => {
                        last_activity = tokio::time::Instant::now();
                    }
                    Some(Err(_)) | None => {
                        let _ = recv_tx.send(ReceiveMessage::WsDisconnect {
                            code: 1006,
                            reason: "connection error".to_string(),
                        }).await;
                        break;
                    }
                    _ => {}
                }
            }
            action = send_rx.recv() => {
                match action {
                    Some(SendAction::WsSend { bytes, text }) => {
                        let msg = if let Some(b) = bytes {
                            Message::Binary(b.to_vec().into())
                        } else if let Some(t) = text {
                            Message::Text(t.into())
                        } else {
                            continue;
                        };
                        if ws.send(msg).await.is_err() {
                            break;
                        }
                    }
                    Some(SendAction::WsClose { code: _, reason }) => {
                        let _ = ws.send(Message::Close(None)).await;
                        let _ = reason;
                        break;
                    }
                    None => break,
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

async fn run_deflate_session(
    upgraded: Upgraded,
    recv_tx: tokio::sync::mpsc::Sender<ReceiveMessage>,
    mut send_rx: tokio::sync::mpsc::Receiver<SendAction>,
    max_size: usize,
    ping_interval: Option<f64>,
    ping_timeout: Option<f64>,
) -> Result<(), WebSocketError> {
    use std::time::Duration;

    let io = TokioIo::new(upgraded);
    let (mut reader, mut writer) = tokio::io::split(io);
    let mut last_activity = tokio::time::Instant::now();
    let mut ping_timer = ping_interval.map(|secs| {
        tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs_f64(secs),
            Duration::from_secs_f64(secs),
        )
    });

    loop {
        tokio::select! {
            _ = async {
                if let Some(timer) = &mut ping_timer {
                    timer.tick().await;
                }
            }, if ping_timer.is_some() => {
                if let Some(timeout) = ping_timeout {
                    if last_activity.elapsed() > Duration::from_secs_f64(timeout) {
                        break;
                    }
                }
                let mut buf = BytesMut::new();
                write_frame(&mut buf, true, false, OpCode::Ping, b"");
                if writer.write_all(&buf).await.is_err() {
                    break;
                }
            }
            frame_result = read_frame(&mut reader) => {
                match frame_result {
                    Ok(RawFrame { opcode: OpCode::Ping, payload, .. }) => {
                        last_activity = tokio::time::Instant::now();
                        let mut buf = BytesMut::new();
                        write_frame(&mut buf, true, false, OpCode::Pong, &payload);
                        if writer.write_all(&buf).await.is_err() {
                            break;
                        }
                    }
                    Ok(RawFrame { opcode: OpCode::Pong, .. }) => {
                        last_activity = tokio::time::Instant::now();
                    }
                    Ok(RawFrame { opcode: OpCode::Close, .. }) => {
                        let _ = recv_tx.send(ReceiveMessage::WsDisconnect {
                            code: 1000,
                            reason: String::new(),
                        }).await;
                        break;
                    }
                    Ok(RawFrame { opcode: OpCode::Text, rsv1, payload, .. }) => {
                        last_activity = tokio::time::Instant::now();
                        let data = if rsv1 {
                            ws_deflate::decompress(&payload).map_err(|e| WebSocketError::IoError(e))?
                        } else {
                            payload
                        };
                        if data.len() > max_size { break; }
                        let text = String::from_utf8_lossy(&data).into_owned();
                        let _ = recv_tx.send(ReceiveMessage::WsReceive {
                            bytes: None,
                            text: Some(text),
                        }).await;
                    }
                    Ok(RawFrame { opcode: OpCode::Binary, rsv1, payload, .. }) => {
                        last_activity = tokio::time::Instant::now();
                        let data = if rsv1 {
                            ws_deflate::decompress(&payload).map_err(|e| WebSocketError::IoError(e))?
                        } else {
                            payload
                        };
                        if data.len() > max_size { break; }
                        let _ = recv_tx.send(ReceiveMessage::WsReceive {
                            bytes: Some(Bytes::from(data)),
                            text: None,
                        }).await;
                    }
                    Err(_) => {
                        let _ = recv_tx.send(ReceiveMessage::WsDisconnect {
                            code: 1006,
                            reason: "connection error".to_string(),
                        }).await;
                        break;
                    }
                    _ => {}
                }
            }
            action = send_rx.recv() => {
                match action {
                    Some(SendAction::WsSend { bytes, text }) => {
                        let (opcode, raw) = if let Some(b) = bytes {
                            (OpCode::Binary, b.to_vec())
                        } else if let Some(t) = text {
                            (OpCode::Text, t.into_bytes())
                        } else {
                            continue;
                        };
                        let compressed = ws_deflate::compress(&raw).map_err(WebSocketError::IoError)?;
                        let mut buf = BytesMut::new();
                        write_frame(&mut buf, true, true, opcode, &compressed);
                        if writer.write_all(&buf).await.is_err() {
                            break;
                        }
                    }
                    Some(SendAction::WsClose { code: _, reason }) => {
                        let mut buf = BytesMut::new();
                        write_frame(&mut buf, true, false, OpCode::Close, reason.as_bytes());
                        let _ = writer.write_all(&buf).await;
                        break;
                    }
                    None => break,
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

//! Shared ASGI HTTP invocation used by Hyper and HTTP/3 handlers.

use crate::bridge::{
    build_http_scope, create_receive_channel, create_send_channel, header_pairs, ReceiveMessage,
    SendAction,
};
use crate::runtime::LoopContext;
use crate::scheduler::AsyncioScheduler;
use crate::state::ServerState;
use bytes::Bytes;
use http::HeaderMap;
use parking_lot::Mutex;
use pyo3::prelude::*;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::error;

struct ResponseState {
    status: u16,
    headers: HeaderMap,
    body: Bytes,
    started: bool,
}

pub struct AsgiHttpRequest {
    pub method: String,
    pub path: String,
    pub raw_path: Vec<u8>,
    pub query: Vec<u8>,
    pub http_version: String,
    pub scheme: String,
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    pub body: Bytes,
    pub server_addr: SocketAddr,
    pub client_addr: Option<SocketAddr>,
}

pub struct AsgiHttpResponse {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

pub async fn run_asgi_http(
    state: Arc<ServerState>,
    scheduler: Arc<AsyncioScheduler>,
    loop_ctx: LoopContext,
    request: AsgiHttpRequest,
) -> AsgiHttpResponse {
    let (recv, recv_tx) = create_receive_channel(32, loop_ctx.clone());
    let (send, mut send_rx) = create_send_channel(32, loop_ctx.clone());

    // Deliver request body before invoking the app (avoid recv race).
    let _ = recv_tx
        .send(ReceiveMessage::HttpRequest {
            body: request.body.clone(),
            more_body: false,
        })
        .await;
    drop(recv_tx);

    let response_state = Arc::new(Mutex::new(ResponseState {
        status: 500,
        headers: HeaderMap::new(),
        body: Bytes::new(),
        started: false,
    }));

    let app_coro = Python::with_gil(|py| -> PyResult<Py<PyAny>> {
        let scope = build_http_scope(
            py,
            &request.method,
            &request.path,
            &request.raw_path,
            &request.query,
            &request.http_version,
            &request.scheme,
            &request.headers,
            request.server_addr,
            request.client_addr,
            &state.config.root_path,
            Some(state.lifespan.state.clone()),
        )?;
        let recv_obj = Py::new(py, recv)?;
        let send_obj = Py::new(py, send)?;
        let result = state.app.bind(py).call1((scope, recv_obj, send_obj))?;
        Ok(result.unbind())
    });

    let bridge_state = response_state.clone();
    let bridge_fut = async move {
        while let Some(action) = send_rx.recv().await {
            let mut st = bridge_state.lock();
            match action {
                SendAction::ResponseStart { status, headers } => {
                    st.status = status;
                    st.headers = headers;
                    st.started = true;
                }
                SendAction::ResponseBody { body, more_body } => {
                    if st.body.is_empty() {
                        st.body = body;
                    } else {
                        let mut combined = st.body.to_vec();
                        combined.extend_from_slice(&body);
                        st.body = Bytes::from(combined);
                    }
                    if !more_body {
                        break;
                    }
                }
                SendAction::PathSend { path } => {
                    drop(st);
                    if let Ok(data) = tokio::fs::read(&path).await {
                        let mut st = bridge_state.lock();
                        st.body = Bytes::from(data);
                        st.status = 200;
                        st.started = true;
                        break;
                    }
                }
                _ => {}
            }
        }
    };

    if let Ok(coro) = app_coro {
        let app_fut = scheduler.run_coroutine(coro);
        tokio::select! {
            res = app_fut => {
                if let Err(e) = res {
                    error!("application error: {e}");
                }
            }
            _ = bridge_fut => {}
        }
    }

    let resp = response_state.lock();
    let mut status = resp.status;
    let mut headers = resp.headers.clone();
    let mut body = resp.body.clone();
    let started = resp.started;
    drop(resp);

    if !started {
        status = 500;
        body = Bytes::from("Internal Server Error");
    }

    if !state.config.extra_headers.is_empty() {
        rusticorn_core::proxy::inject_extra_headers(&mut headers, &state.config.extra_headers);
    }

    AsgiHttpResponse {
        status,
        headers,
        body,
    }
}

pub fn header_pairs_from_map(headers: &HeaderMap) -> Vec<(Vec<u8>, Vec<u8>)> {
    header_pairs(headers)
}

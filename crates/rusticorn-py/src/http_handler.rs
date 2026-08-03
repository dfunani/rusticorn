use crate::bridge::{
    build_http_scope, create_receive_channel, create_send_channel, header_pairs, ReceiveMessage,
    SendAction,
};
use crate::runtime::LoopContext;
use crate::scheduler::AsyncioScheduler;
use crate::state::ServerState;
use bytes::Bytes;
use futures_util::StreamExt;
use http::header;
use http::{StatusCode, Version};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use http_body::Frame;
use hyper::body::Incoming;
use hyper::{Request, Response};
use parking_lot::Mutex;
use pyo3::prelude::*;
use rusticorn_core::access_log::AccessLogEntry;
use rusticorn_core::proxy::{apply_proxy_headers, inject_extra_headers};
use rusticorn_core::static_files::{
    is_not_modified, load_static_meta, match_static_map, not_modified_headers, parse_range_header,
    resolve_static_path, static_response_headers, static_status, StaticFileMeta,
};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;
use tracing::{error, info};

pub type HttpBody = BoxBody<Bytes, std::io::Error>;
pub type HttpResponse = Response<HttpBody>;

struct ResponseState {
    status: u16,
    headers: http::HeaderMap,
    body: Bytes,
    started: bool,
    pathsend: Option<PathBuf>,
}

pub fn boxed_full(body: Bytes) -> HttpResponse {
    Response::builder()
        .body(
            Full::new(body)
                .map_err(std::io::Error::other)
                .boxed(),
        )
        .unwrap_or_else(|_| internal_error())
}

pub fn boxed_response(response: Response<Full<Bytes>>) -> HttpResponse {
    response.map(|body| body.map_err(std::io::Error::other).boxed())
}

pub async fn handle_http_request(
    req: Request<Incoming>,
    state: Arc<ServerState>,
    server_addr: SocketAddr,
    client_addr: Option<SocketAddr>,
    loop_ctx: LoopContext,
    scheduler: Arc<AsyncioScheduler>,
) -> Result<HttpResponse, hyper::Error> {
    let started = Instant::now();
    let method = req.method().clone();
    let uri = req.uri().clone();
    let version = req.version();
    let path = uri.path().to_string();

    if let Some(ref health) = state.config.health_path {
        if path == health.as_str() {
            return Ok(boxed_full(Bytes::from("OK")));
        }
    }

    if let Some(ref ready) = state.config.ready_path {
        if path == ready.as_str() {
            let status = if state.lifespan.ready.load(std::sync::atomic::Ordering::SeqCst) {
                StatusCode::OK
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            };
            let body = if status == StatusCode::OK {
                "READY"
            } else {
                "NOT READY"
            };
            return Ok(Response::builder()
                .status(status)
                .body(
                    Full::new(Bytes::from(body))
                        .map_err(std::io::Error::other)
                        .boxed(),
                )
                .unwrap());
        }
    }

    if let Some(ref metrics_path) = state.config.metrics_path {
        if path == metrics_path.as_str() {
            let body = state.metrics.prometheus_text();
            return Ok(Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")
                .body(
                    Full::new(Bytes::from(body))
                        .map_err(std::io::Error::other)
                        .boxed(),
                )
                .unwrap());
        }
    }

    if let Some(map) = match_static_map(&path, &state.config.static_maps) {
        if let Some(file_path) = resolve_static_path(&path, map) {
            match load_static_meta(&file_path, map.expires).await {
                Ok(Some(meta)) => {
                    let req_headers = req.headers();
                    if is_not_modified(
                        req_headers,
                        &meta.etag,
                        meta.last_modified.as_ref(),
                    ) {
                        return Ok(build_static_not_modified(meta));
                    }
                    let range = req_headers
                        .get(header::RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|r| parse_range_header(r, meta.len));
                    return build_static_stream_response(meta, range).await;
                }
                Ok(None) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => error!("static file error: {e}"),
            }
        }
    }

    let scheme = if state.config.is_ssl() {
        "https".to_string()
    } else {
        "http".to_string()
    };

    let headers = req.headers().clone();
    let (client, scheme) = apply_proxy_headers(
        &headers,
        client_addr,
        &scheme,
        &state.config.forwarded_allow_ips,
        state.config.proxy_headers,
    );

    let query = uri.query().unwrap_or("").as_bytes().to_vec();
    let raw_path = uri.path().as_bytes().to_vec();
    let header_vec = header_pairs(&headers);

    let (parts, body) = req.into_parts();

    let queue = state.config.ws_max_queue.max(1);
    let (recv, recv_tx) = create_receive_channel(queue, loop_ctx.clone());
    let (send, mut send_rx) = create_send_channel(queue, loop_ctx.clone());

    let body_tx = recv_tx.clone();
    tokio::spawn(async move {
        let mut stream = body.into_data_stream();
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(data) => {
                    let _ = body_tx
                        .send(ReceiveMessage::HttpRequest {
                            body: data,
                            more_body: true,
                        })
                        .await;
                }
                Err(_) => {
                    let _ = body_tx.send(ReceiveMessage::HttpDisconnect).await;
                    return;
                }
            }
        }
        let _ = body_tx
            .send(ReceiveMessage::HttpRequest {
                body: Bytes::new(),
                more_body: false,
            })
            .await;
    });

    let response_state = Arc::new(Mutex::new(ResponseState {
        status: 500,
        headers: http::HeaderMap::new(),
        body: Bytes::new(),
        started: false,
        pathsend: None,
    }));

    let app_coro = Python::with_gil(|py| -> PyResult<Py<PyAny>> {
        let scope = build_http_scope(
            py,
            method.as_str(),
            uri.path(),
            &raw_path,
            &query,
            match version {
                Version::HTTP_11 => "1.1",
                Version::HTTP_2 => "2",
                Version::HTTP_10 => "1.0",
                _ => "1.1",
            },
            &scheme,
            &header_vec,
            server_addr,
            client,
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
                    st.pathsend = Some(path);
                    if !st.started {
                        st.status = 200;
                        st.started = true;
                    }
                    break;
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

    let (mut response_status, mut response_headers, mut response_body, response_started, pathsend) = {
        let resp = response_state.lock();
        (
            resp.status,
            resp.headers.clone(),
            resp.body.clone(),
            resp.started,
            resp.pathsend.clone(),
        )
    };

    if let Some(file_path) = pathsend {
        if !response_started {
            response_status = 200;
        }
        apply_response_headers(&state, &mut response_headers);
        let status =
            StatusCode::from_u16(response_status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        if state.config.access_log {
            let entry = AccessLogEntry {
                client,
                method,
                path,
                version,
                status,
                started,
            };
            info!("{}", entry.format());
        }
        let _ = parts;
        return build_pathsend_response(file_path, status, response_headers).await;
    }

    if !response_started {
        response_status = 500;
        response_body = Bytes::from("Internal Server Error");
    }

    apply_response_headers(&state, &mut response_headers);

    let status = StatusCode::from_u16(response_status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

    if state.config.access_log {
        let entry = AccessLogEntry {
            client,
            method,
            path,
            version,
            status,
            started,
        };
        info!("{}", entry.format());
    }

    let mut builder = Response::builder().status(status);
    for (k, v) in response_headers.iter() {
        builder = builder.header(k, v);
    }
    if !response_headers.contains_key(header::CONTENT_LENGTH) && !response_body.is_empty() {
        builder = builder.header(header::CONTENT_LENGTH, response_body.len().to_string());
    }

    let _ = parts;
    Ok(builder
        .body(
            Full::new(response_body)
                .map_err(std::io::Error::other)
                .boxed(),
        )
        .unwrap_or_else(|_| internal_error()))
}

fn apply_response_headers(state: &ServerState, headers: &mut http::HeaderMap) {
    if !state.config.extra_headers.is_empty() {
        inject_extra_headers(headers, &state.config.extra_headers);
    }
    if state.config.server_header && !headers.contains_key(header::SERVER) {
        headers.insert(header::SERVER, http::HeaderValue::from_static("rusticorn"));
    }
    if state.config.date_header && !headers.contains_key(header::DATE) {
        if let Ok(date) = http::HeaderValue::from_str(&httpdate::fmt_http_date(
            std::time::SystemTime::now(),
        )) {
            headers.insert(header::DATE, date);
        }
    }
}

async fn build_static_stream_response(
    meta: StaticFileMeta,
    range: Option<rusticorn_core::static_files::ByteRange>,
) -> Result<HttpResponse, hyper::Error> {
    let status = static_status(range);
    let headers = static_response_headers(&meta, range);
    let stream_len = range.map(|r| r.end - r.start + 1).unwrap_or(meta.len);

    let mut file = match tokio::fs::File::open(&meta.path).await {
        Ok(f) => f,
        Err(_) => return Ok(internal_error()),
    };

    if let Some(r) = range {
        if file
            .seek(SeekFrom::Start(r.start))
            .await
            .is_err()
        {
            return Ok(internal_error());
        }
    }

    let limited = file.take(stream_len);
    let stream = ReaderStream::new(limited);
    let framed = stream.map(|result| result.map(Frame::data));
    let body = BodyExt::boxed(StreamBody::new(framed));

    let mut builder = Response::builder().status(status);
    for (k, v) in headers.iter() {
        builder = builder.header(k, v);
    }
    Ok(builder.body(body).unwrap())
}

fn build_static_not_modified(meta: StaticFileMeta) -> HttpResponse {
    let headers = not_modified_headers(&meta);
    let mut builder = Response::builder().status(StatusCode::NOT_MODIFIED);
    for (k, v) in headers.iter() {
        builder = builder.header(k, v);
    }
    builder
        .body(
            Full::new(Bytes::new())
                .map_err(std::io::Error::other)
                .boxed(),
        )
        .unwrap()
}

async fn build_pathsend_response(
    path: PathBuf,
    status: StatusCode,
    mut headers: http::HeaderMap,
) -> Result<HttpResponse, hyper::Error> {
    let meta = match tokio::fs::metadata(&path).await {
        Ok(m) => m,
        Err(_) => {
            return Ok(Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(
                    Full::new(Bytes::from("Not Found"))
                        .map_err(std::io::Error::other)
                        .boxed(),
                )
                .unwrap());
        }
    };

    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(_) => {
            return Ok(Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(
                    Full::new(Bytes::from("Not Found"))
                        .map_err(std::io::Error::other)
                        .boxed(),
                )
                .unwrap());
        }
    };

    if !headers.contains_key(header::CONTENT_LENGTH) {
        if let Ok(val) = http::HeaderValue::from_str(&meta.len().to_string()) {
            headers.insert(header::CONTENT_LENGTH, val);
        }
    }

    let stream = ReaderStream::new(file);
    let framed = stream.map(|result| result.map(Frame::data));
    let body = BodyExt::boxed(StreamBody::new(framed));

    let mut builder = Response::builder().status(status);
    for (k, v) in headers.iter() {
        builder = builder.header(k, v);
    }
    Ok(builder.body(body).unwrap())
}

fn internal_error() -> HttpResponse {
    Response::builder()
        .status(StatusCode::INTERNAL_SERVER_ERROR)
        .body(
            Full::new(Bytes::from("Internal Server Error"))
                .map_err(std::io::Error::other)
                .boxed(),
        )
        .unwrap()
}

pub fn is_websocket_upgrade(req: &Request<Incoming>) -> bool {
    req.method() == http::Method::GET
        && req
            .headers()
            .get(header::UPGRADE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("websocket"))
            .unwrap_or(false)
        && req.headers().contains_key(header::SEC_WEBSOCKET_KEY)
}

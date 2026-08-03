use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::runtime::{future_into_py, LoopContext};

#[derive(Debug)]
pub enum SendAction {
    ResponseStart { status: u16, headers: HeaderMap },
    ResponseBody { body: Bytes, more_body: bool },
    PathSend { path: PathBuf },
    WsAccept { subprotocol: Option<String>, headers: HeaderMap },
    WsSend { bytes: Option<Bytes>, text: Option<String> },
    WsClose { code: u16, reason: String },
    HttpDeny { status: u16, headers: HeaderMap, body: Bytes },
    LifespanStartupComplete,
    LifespanStartupFailed { message: String },
    LifespanShutdownComplete,
    LifespanShutdownFailed { message: String },
}

#[pyclass]
pub struct SendChannel {
    inner: Arc<Mutex<tokio::sync::mpsc::Sender<SendAction>>>,
    loop_ctx: LoopContext,
    started: Arc<std::sync::atomic::AtomicBool>,
}

impl SendChannel {
    pub fn new_internal(
        tx: tokio::sync::mpsc::Sender<SendAction>,
        loop_ctx: LoopContext,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(tx)),
            loop_ctx,
            started: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
}

#[pymethods]
impl SendChannel {
    fn __call__<'py>(
        &self,
        py: Python<'py>,
        message: Bound<'py, PyDict>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let inner = self.inner.clone();
        let started = self.started.clone();
        let locals = self.loop_ctx.task_locals(py);
        let msg = message.unbind();

        future_into_py(
            py,
            &locals,
            async move {
                let action = Python::with_gil(|py| -> PyResult<SendAction> {
                    let dict = msg.bind(py);
                    let msg_type: String = dict.get_item("type")?.unwrap().extract()?;

                    match msg_type.as_str() {
                        "http.response.start" => {
                            started.store(true, std::sync::atomic::Ordering::SeqCst);
                            let status: u16 = dict.get_item("status")?.unwrap().extract()?;
                            let headers = extract_headers(dict)?;
                            Ok(SendAction::ResponseStart { status, headers })
                        }
                        "http.response.body" => {
                            let body = dict.get_item("body")?.unwrap();
                            let body_bytes = body.downcast::<PyBytes>()?;
                            let more_body: bool = dict
                                .get_item("more_body")?
                                .map(|v| v.extract())
                                .transpose()?
                                .unwrap_or(false);
                            Ok(SendAction::ResponseBody {
                                body: Bytes::copy_from_slice(body_bytes.as_bytes()),
                                more_body,
                            })
                        }
                        "http.response.pathsend" => {
                            let path: String = dict.get_item("path")?.unwrap().extract()?;
                            Ok(SendAction::PathSend {
                                path: PathBuf::from(path),
                            })
                        }
                        "websocket.accept" => {
                            let subprotocol: Option<String> = dict
                                .get_item("subprotocol")?
                                .map(|v| v.extract())
                                .transpose()?;
                            let headers = extract_headers(dict)?;
                            Ok(SendAction::WsAccept {
                                subprotocol,
                                headers,
                            })
                        }
                        "websocket.send" => {
                            let mut bin: Option<Bytes> = None;
                            if let Some(item) = dict.get_item("bytes")? {
                                let b = item.downcast::<PyBytes>()?;
                                bin = Some(Bytes::copy_from_slice(b.as_bytes()));
                            }
                            let text: Option<String> = dict
                                .get_item("text")?
                                .map(|v| v.extract())
                                .transpose()?;
                            Ok(SendAction::WsSend { bytes: bin, text })
                        }
                        "websocket.close" => {
                            let code: u16 = dict
                                .get_item("code")?
                                .map(|v| v.extract())
                                .transpose()?
                                .unwrap_or(1000);
                            let reason: String = dict
                                .get_item("reason")?
                                .map(|v| v.extract())
                                .transpose()?
                                .unwrap_or_default();
                            Ok(SendAction::WsClose { code, reason })
                        }
                        "websocket.http.response.start" => {
                            let status: u16 = dict.get_item("status")?.unwrap().extract()?;
                            let headers = extract_headers(dict)?;
                            Ok(SendAction::HttpDeny {
                                status,
                                headers,
                                body: Bytes::new(),
                            })
                        }
                        "lifespan.startup.complete" => Ok(SendAction::LifespanStartupComplete),
                        "lifespan.startup.failed" => {
                            let message: String = dict
                                .get_item("message")?
                                .and_then(|v| v.extract().ok())
                                .unwrap_or_else(|| "startup failed".to_string());
                            Ok(SendAction::LifespanStartupFailed { message })
                        }
                        "lifespan.shutdown.complete" => Ok(SendAction::LifespanShutdownComplete),
                        "lifespan.shutdown.failed" => {
                            let message: String = dict
                                .get_item("message")?
                                .and_then(|v| v.extract().ok())
                                .unwrap_or_else(|| "shutdown failed".to_string());
                            Ok(SendAction::LifespanShutdownFailed { message })
                        }
                        other => Err(pyo3::exceptions::PyValueError::new_err(format!(
                            "unknown ASGI message type: {other}"
                        ))),
                    }
                })?;

                let tx = inner.lock().await;
                tx.send(action).await.map_err(|_| {
                    pyo3::exceptions::PyRuntimeError::new_err("send channel closed")
                })?;
                Ok(Python::with_gil(|py| py.None()))
            },
        )
    }
}

fn extract_headers(dict: &Bound<'_, PyDict>) -> PyResult<HeaderMap> {
    let mut headers = HeaderMap::new();
    if let Ok(Some(items)) = dict.get_item("headers") {
        for item in items.downcast::<pyo3::types::PyList>()?.iter() {
            let pair = item.downcast::<pyo3::types::PyTuple>()?;
            let name_bytes = pair.get_item(0)?.downcast::<PyBytes>()?.as_bytes().to_vec();
            let value_bytes = pair.get_item(1)?.downcast::<PyBytes>()?.as_bytes().to_vec();
            if let (Ok(n), Ok(v)) = (
                HeaderName::from_bytes(&name_bytes),
                HeaderValue::from_bytes(&value_bytes),
            ) {
                headers.append(n, v);
            }
        }
    }
    Ok(headers)
}

pub fn create_send_channel(
    capacity: usize,
    loop_ctx: LoopContext,
) -> (SendChannel, tokio::sync::mpsc::Receiver<SendAction>) {
    let (tx, rx) = tokio::sync::mpsc::channel(capacity);
    (SendChannel::new_internal(tx, loop_ctx.clone()), rx)
}

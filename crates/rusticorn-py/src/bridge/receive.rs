use bytes::Bytes;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use std::sync::Arc;
use tokio::sync::Mutex;

use crate::runtime::{future_into_py, LoopContext};

#[derive(Debug, Clone)]
pub enum ReceiveMessage {
    HttpRequest { body: Bytes, more_body: bool },
    HttpDisconnect,
    WsConnect,
    WsReceive { bytes: Option<Bytes>, text: Option<String> },
    WsDisconnect { code: u16, reason: String },
    LifespanStartup,
    LifespanShutdown,
}

#[pyclass]
pub struct ReceiveChannel {
    inner: Arc<Mutex<tokio::sync::mpsc::Receiver<ReceiveMessage>>>,
    disconnected: Arc<std::sync::atomic::AtomicBool>,
    loop_ctx: LoopContext,
}

impl ReceiveChannel {
    pub fn new_internal(
        rx: tokio::sync::mpsc::Receiver<ReceiveMessage>,
        loop_ctx: LoopContext,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(rx)),
            disconnected: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            loop_ctx,
        }
    }
}

#[pymethods]
impl ReceiveChannel {
    fn __call__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let inner = self.inner.clone();
        let disconnected = self.disconnected.clone();
        let locals = self.loop_ctx.task_locals(py);

        future_into_py(
            py,
            &locals,
            async move {
                let mut rx = inner.lock().await;
                match rx.recv().await {
                    Some(ReceiveMessage::HttpRequest { body, more_body }) => {
                        Python::with_gil(|py| {
                            let msg = PyDict::new(py);
                            msg.set_item("type", "http.request")?;
                            msg.set_item("body", PyBytes::new(py, &body))?;
                            msg.set_item("more_body", more_body)?;
                            Ok(msg.into())
                        })
                    }
                    Some(ReceiveMessage::HttpDisconnect) | None => {
                        disconnected.store(true, std::sync::atomic::Ordering::SeqCst);
                        Python::with_gil(|py| {
                            let msg = PyDict::new(py);
                            msg.set_item("type", "http.disconnect")?;
                            Ok(msg.into())
                        })
                    }
                    Some(ReceiveMessage::WsConnect) => Python::with_gil(|py| {
                        let msg = PyDict::new(py);
                        msg.set_item("type", "websocket.connect")?;
                        Ok(msg.into())
                    }),
                    Some(ReceiveMessage::WsReceive { bytes, text }) => Python::with_gil(|py| {
                        let msg = PyDict::new(py);
                        msg.set_item("type", "websocket.receive")?;
                        if let Some(b) = bytes {
                            msg.set_item("bytes", PyBytes::new(py, &b))?;
                        } else if let Some(t) = text {
                            msg.set_item("text", t)?;
                        }
                        Ok(msg.into())
                    }),
                    Some(ReceiveMessage::WsDisconnect { code, reason }) => {
                        disconnected.store(true, std::sync::atomic::Ordering::SeqCst);
                        Python::with_gil(|py| {
                            let msg = PyDict::new(py);
                            msg.set_item("type", "websocket.disconnect")?;
                            msg.set_item("code", code)?;
                            msg.set_item("reason", reason)?;
                            Ok(msg.into())
                        })
                    }
                    Some(ReceiveMessage::LifespanStartup) => Python::with_gil(|py| {
                        let msg = PyDict::new(py);
                        msg.set_item("type", "lifespan.startup")?;
                        Ok(msg.into())
                    }),
                    Some(ReceiveMessage::LifespanShutdown) => Python::with_gil(|py| {
                        let msg = PyDict::new(py);
                        msg.set_item("type", "lifespan.shutdown")?;
                        Ok(msg.into())
                    }),
                }
            },
        )
    }
}

pub fn create_receive_channel(
    capacity: usize,
    loop_ctx: LoopContext,
) -> (ReceiveChannel, tokio::sync::mpsc::Sender<ReceiveMessage>) {
    let (tx, rx) = tokio::sync::mpsc::channel(capacity);
    (ReceiveChannel::new_internal(rx, loop_ctx.clone()), tx)
}

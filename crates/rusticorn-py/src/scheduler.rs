use pyo3::prelude::*;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

/// Runs a dedicated Python asyncio event loop on a background thread.
pub struct AsyncioScheduler {
    event_loop: Py<PyAny>,
    _thread: JoinHandle<()>,
}

impl AsyncioScheduler {
    pub fn start(py: Python<'_>) -> PyResult<Arc<Self>> {
        let asyncio = py.import("asyncio")?;
        let loop_obj = asyncio.call_method0("new_event_loop")?;
        let event_loop = loop_obj.unbind();

        let thread_loop = Python::with_gil(|py| event_loop.clone_ref(py));
        let thread = thread::spawn(move || {
            Python::with_gil(|py| {
                let asyncio = py.import("asyncio").expect("asyncio");
                let _ = asyncio.call_method1("set_event_loop", (thread_loop.bind(py),));
                let _ = thread_loop.bind(py).call_method0("run_forever");
            });
        });

        Ok(Arc::new(Self {
            event_loop,
            _thread: thread,
        }))
    }

    pub fn loop_context(&self, py: Python<'_>) -> crate::runtime::LoopContext {
        crate::runtime::LoopContext::new(self.event_loop.clone_ref(py))
    }

    /// Run a Python coroutine on the asyncio thread and await its result.
    pub async fn run_coroutine(&self, awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
        let event_loop = Python::with_gil(|py| self.event_loop.clone_ref(py));
        let awaitable = Python::with_gil(|py| awaitable.clone_ref(py));

        tokio::task::spawn_blocking(move || {
            Python::with_gil(|py| -> PyResult<Py<PyAny>> {
                let asyncio = py.import("asyncio")?;
                let fut = asyncio.call_method1(
                    "run_coroutine_threadsafe",
                    (awaitable.bind(py), event_loop.bind(py)),
                )?;
                Ok(fut.call_method0("result")?.unbind())
            })
        })
        .await
        .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(format!("asyncio thread failed: {e}")))?
    }
}

impl Drop for AsyncioScheduler {
    fn drop(&mut self) {
        let _ = Python::with_gil(|py| {
            let _ = self.event_loop.bind(py).call_method0("stop");
        });
    }
}

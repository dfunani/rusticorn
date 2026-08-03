use pyo3::prelude::*;
use pyo3_async_runtimes::TaskLocals;

/// Handle to the Python asyncio event loop (clone via GIL).
pub struct LoopContext {
    event_loop: Py<PyAny>,
}

impl Clone for LoopContext {
    fn clone(&self) -> Self {
        Python::with_gil(|py| Self {
            event_loop: self.event_loop.clone_ref(py),
        })
    }
}

impl LoopContext {
    pub fn new(event_loop: Py<PyAny>) -> Self {
        Self { event_loop }
    }

    pub fn from_running_loop(py: Python<'_>) -> PyResult<Self> {
        let asyncio = py.import("asyncio")?;
        let loop_obj = asyncio.call_method0("get_running_loop")?;
        Ok(Self::new(loop_obj.unbind()))
    }

    pub fn ensure_event_loop(py: Python<'_>) -> PyResult<Self> {
        let asyncio = py.import("asyncio")?;
        if let Ok(loop_obj) = asyncio.call_method0("get_running_loop") {
            return Ok(Self::new(loop_obj.unbind()));
        }
        let loop_obj = asyncio.call_method0("new_event_loop")?;
        asyncio.call_method1("set_event_loop", (loop_obj.clone(),))?;
        Ok(Self::new(loop_obj.unbind()))
    }

    pub fn task_locals(&self, py: Python<'_>) -> TaskLocals {
        TaskLocals::new(self.event_loop.bind(py).clone())
    }

    pub fn clone_app(&self, py: Python<'_>, app: &Py<PyAny>) -> Py<PyAny> {
        app.clone_ref(py)
    }
}

pub fn into_future(
    locals: &TaskLocals,
    awaitable: Bound<'_, PyAny>,
) -> PyResult<impl std::future::Future<Output = PyResult<PyObject>> + Send> {
    pyo3_async_runtimes::into_future_with_locals(locals, awaitable)
}

pub fn future_into_py<'py>(
    py: Python<'py>,
    locals: &TaskLocals,
    fut: impl std::future::Future<Output = PyResult<PyObject>> + Send + 'static,
) -> PyResult<Bound<'py, PyAny>> {
    pyo3_async_runtimes::tokio::future_into_py_with_locals(py, locals.clone_ref(py), fut)
}

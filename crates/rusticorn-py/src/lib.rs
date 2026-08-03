//! PyO3 extension module `_rusticorn` — Python-facing Rust API.

mod asgi_http;
mod bridge;
mod http_handler;
mod http3;
mod lifespan;
mod runtime;
mod scheduler;
mod server;
mod state;
mod websocket;
mod ws_deflate;
mod ws_framing;

use pyo3::prelude::*;
use pyo3::types::PyDict;
use rusticorn_core::config::ServerConfig;

pub use bridge::{ReceiveChannel, SendChannel};

/// Rusticorn version string (matches Cargo workspace version).
#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_config(config: &Bound<'_, PyDict>) -> PyResult<ServerConfig> {
    Python::with_gil(|py| {
        let json = py.import("json")?;
        let dumped = json.call_method1("dumps", (config,))?;
        let json_str: String = dumped.extract()?;
        ServerConfig::from_json(&json_str).map_err(|e| {
            pyo3::exceptions::PyValueError::new_err(format!("invalid config: {e}"))
        })
    })
}

/// Run the ASGI server (blocking). Called from Python main thread.
#[pyfunction]
fn run_server(py: Python<'_>, app: Py<PyAny>, config: Bound<'_, PyDict>) -> PyResult<()> {
    let server_config = parse_config(&config)?;
    pyo3_async_runtimes::tokio::run(py, async move {
        server::serve(app, server_config)
            .await
            .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
    })
}

/// Run the ASGI server (async coroutine). For programmatic async usage.
#[pyfunction]
fn serve<'py>(
    py: Python<'py>,
    app: Py<PyAny>,
    config: Bound<'py, PyDict>,
) -> PyResult<Bound<'py, PyAny>> {
    let server_config = parse_config(&config)?;
    let locals = pyo3_async_runtimes::tokio::get_current_locals(py)?;
    pyo3_async_runtimes::tokio::future_into_py_with_locals(
        py,
        locals,
        async move {
            server::serve(app, server_config)
                .await
                .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
        },
    )
}

/// Signal the running server to begin graceful shutdown.
#[pyfunction]
fn request_shutdown() {
    server::request_shutdown_signal();
}

/// Python module initialization.
#[pymodule]
fn _rusticorn(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(run_server, m)?)?;
    m.add_function(wrap_pyfunction!(serve, m)?)?;
    m.add_function(wrap_pyfunction!(request_shutdown, m)?)?;
    m.add_class::<ReceiveChannel>()?;
    m.add_class::<SendChannel>()?;
    Ok(())
}

use pyo3::{prelude::*, types::PyDict};
use rusticorn_core::config::ServerConfig;

#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_config(config: Bound<'_, PyDict>) -> PyResult<ServerConfig> {
    Python::with_gil(|python| {
        let json = python.import("json")?;
        let dumped = json.call_method1("dumps", (config,))?;
        let json_string: String = dumped.extract()?;
        ServerConfig::from_json(&json_string).map_err(|e| {
            pyo3::exceptions::PyValueError::new_err(format!("Failed to parse config: {}", e))
        })
    })
}

#[pyfunction]
fn run_server(python: Python<'_>, config: Bound<'_, PyDict>) -> Result<(), PyErr> {
    let server_config = parse_config(config)?;
    pyo3_async_runtimes::tokio::run(python, async move {
        server::serve(app, config)
            .await
            .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
    })
}

#[pymodule]
fn _rusticorn(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(version, module)?)?;
    module.add_function(wrap_pyfunction!(run_server, module)?)?;
    Ok(())
}

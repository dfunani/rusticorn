use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyTuple};
use rusticorn_core::config::LifespanMode;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

pub type LifespanState = Arc<parking_lot::RwLock<HashMap<String, Py<PyAny>>>>;

pub fn build_http_scope<'py>(
    py: Python<'py>,
    method: &str,
    path: &str,
    raw_path: &[u8],
    query_string: &[u8],
    http_version: &str,
    scheme: &str,
    headers: &[(Vec<u8>, Vec<u8>)],
    server: SocketAddr,
    client: Option<SocketAddr>,
    root_path: &str,
    state: Option<LifespanState>,
) -> PyResult<Bound<'py, PyDict>> {
    let scope = PyDict::new(py);
    scope.set_item("type", "http")?;
    let asgi = PyDict::new(py);
    asgi.set_item("version", "3.0")?;
    asgi.set_item("spec_version", "2.4")?;
    scope.set_item("asgi", asgi)?;
    scope.set_item("http_version", http_version)?;
    scope.set_item("method", method)?;
    scope.set_item("scheme", scheme)?;
    scope.set_item("path", path)?;
    scope.set_item("raw_path", PyBytes::new(py, raw_path))?;
    scope.set_item("query_string", PyBytes::new(py, query_string))?;
    scope.set_item("root_path", root_path)?;

    let header_list = PyList::empty(py);
    for (k, v) in headers {
        header_list.append((PyBytes::new(py, k), PyBytes::new(py, v)))?;
    }
    scope.set_item("headers", header_list)?;

    scope.set_item("server", (server.ip().to_string(), server.port()))?;

    if let Some(client) = client {
        scope.set_item("client", (client.ip().to_string(), client.port()))?;
    }

    if let Some(state) = state {
        let state_guard = state.read();
        if !state_guard.is_empty() {
            let state_dict = PyDict::new(py);
            for (k, v) in state_guard.iter() {
                state_dict.set_item(k, v.bind(py))?;
            }
            scope.set_item("state", state_dict)?;
        }
    }

    Ok(scope)
}

pub fn build_websocket_scope<'py>(
    py: Python<'py>,
    path: &str,
    raw_path: &[u8],
    query_string: &[u8],
    scheme: &str,
    headers: &[(Vec<u8>, Vec<u8>)],
    server: SocketAddr,
    client: Option<SocketAddr>,
    root_path: &str,
    subprotocols: Vec<String>,
    state: Option<LifespanState>,
) -> PyResult<Bound<'py, PyDict>> {
    let scope = PyDict::new(py);
    scope.set_item("type", "websocket")?;
    let asgi = PyDict::new(py);
    asgi.set_item("version", "3.0")?;
    asgi.set_item("spec_version", "2.4")?;
    scope.set_item("asgi", asgi)?;
    scope.set_item("http_version", "1.1")?;
    scope.set_item("scheme", scheme)?;
    scope.set_item("path", path)?;
    scope.set_item("raw_path", PyBytes::new(py, raw_path))?;
    scope.set_item("query_string", PyBytes::new(py, query_string))?;
    scope.set_item("root_path", root_path)?;

    let header_list = PyList::empty(py);
    for (k, v) in headers {
        header_list.append((PyBytes::new(py, k), PyBytes::new(py, v)))?;
    }
    scope.set_item("headers", header_list)?;
    scope.set_item("server", (server.ip().to_string(), server.port()))?;

    if let Some(client) = client {
        scope.set_item("client", (client.ip().to_string(), client.port()))?;
    }

    let subproto_list = PyList::empty(py);
    for sp in subprotocols {
        subproto_list.append(sp)?;
    }
    scope.set_item("subprotocols", subproto_list)?;

    if let Some(state) = state {
        let state_guard = state.read();
        if !state_guard.is_empty() {
            let state_dict = PyDict::new(py);
            for (k, v) in state_guard.iter() {
                state_dict.set_item(k, v.bind(py))?;
            }
            scope.set_item("state", state_dict)?;
        }
    }

    Ok(scope)
}

pub fn build_lifespan_scope<'py>(py: Python<'py>, state: LifespanState) -> PyResult<Bound<'py, PyDict>> {
    let scope = PyDict::new(py);
    scope.set_item("type", "lifespan")?;
    let asgi = PyDict::new(py);
    asgi.set_item("version", "3.0")?;
    asgi.set_item("spec_version", "2.0")?;
    scope.set_item("asgi", asgi)?;
    scope.set_item("state", PyDict::new(py))?;
    Ok(scope)
}

pub fn header_pairs(headers: &http::HeaderMap) -> Vec<(Vec<u8>, Vec<u8>)> {
    headers
        .iter()
        .map(|(k, v)| (k.as_str().as_bytes().to_vec(), v.as_bytes().to_vec()))
        .collect()
}

pub fn lifespan_enabled(mode: LifespanMode, app: &Bound<'_, PyAny>) -> bool {
    match mode {
        LifespanMode::On => true,
        LifespanMode::Off => false,
        LifespanMode::Auto => app.hasattr("__lifespan__").unwrap_or(false)
            || app.hasattr("lifespan").unwrap_or(false),
    }
}

pub fn store_state_from_scope(state: &LifespanState, scope: &Bound<'_, PyDict>) {
    if let Ok(Some(scope_state)) = scope.get_item("state") {
        if let Ok(dict) = scope_state.downcast::<PyDict>() {
            let mut guard = state.write();
            guard.clear();
            for (k, v) in dict.iter() {
                if let Ok(key) = k.extract::<String>() {
                    guard.insert(key, v.unbind());
                }
            }
        }
    }
}

pub fn copy_state_to_scope<'py>(
    py: Python<'py>,
    scope: &Bound<'py, PyDict>,
    state: &LifespanState,
) -> PyResult<()> {
    let guard = state.read();
    if guard.is_empty() {
        return Ok(());
    }
    let state_dict = PyDict::new(py);
    for (k, v) in guard.iter() {
        state_dict.set_item(k, v.bind(py))?;
    }
    scope.set_item("state", state_dict)?;
    Ok(())
}

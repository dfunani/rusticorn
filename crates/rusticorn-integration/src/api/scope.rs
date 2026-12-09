use pyo3::prelude::*;
use pyo3::types::PyBytes;
use rusticorn_core::api::Scope;
use std::net::SocketAddr;

pub struct Scope {
    pub python: Python<'py>,
    pub method: &str,
    pub path: &str,
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    pub server: SocketAddr,
    pub client: Option<SocketAddr>,
}

impl Scope {
    pub fn new<'py>(
        python: Python<'py>,
        method: &str,
        path: &str,
        headers: &[(Vec<u8>, Vec<u8>)],
        server: SocketAddr,
        client: Option<SocketAddr>,
    ) -> Self {
        Scope {
            python,
            method,
            path,
            headers,
            server,
            client,
        }
    }
    pub fn to_pyobject<'py>(&self, python: Python<'py>) -> Bound<'py, PyObject> {
        let dict = PyDict::new(python);
        dict.set_item("method", self.method.as_str())?;
        dict.set_item("path", self.path.as_str())?;
        dict.set_item(
            "headers",
            self.headers
                .iter()
                .map(|(k, v)| (k.as_slice(), v.as_slice()))
                .collect::<Vec<_>>(),
        )?;
        dict.set_item("host", self.host.to_string())?;
        dict.set_item("body", self.body.as_slice())?;
        dict.into_py(python)
    }
}

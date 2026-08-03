use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub uds: Option<PathBuf>,
    pub fd: Option<i32>,
    pub workers: usize,
    pub reuse_port: bool,
    pub threads: Option<usize>,
    pub py_threads: usize,
    pub backlog: u32,
    pub backpressure: Option<usize>,
    pub blocking_threads: usize,
    pub root_path: String,
    pub proxy_headers: bool,
    pub forwarded_allow_ips: Vec<String>,
    pub access_log: bool,
    pub log_level: String,
    pub timeout_keep_alive: u64,
    pub timeout_graceful_shutdown: Option<u64>,
    pub limit_concurrency: Option<usize>,
    pub limit_max_requests: Option<u64>,
    pub ssl_certfile: Option<PathBuf>,
    pub ssl_keyfile: Option<PathBuf>,
    pub ssl_keyfile_password: Option<String>,
    pub ssl_ca_certs: Option<PathBuf>,
    pub ssl_ciphers: String,
    pub lifespan: LifespanMode,
    pub ws_max_size: usize,
    pub ws_max_queue: usize,
    pub ws_ping_interval: Option<f64>,
    pub ws_ping_timeout: Option<f64>,
    pub ws_per_message_deflate: bool,
    pub server_header: bool,
    pub date_header: bool,
    pub extra_headers: Vec<(String, String)>,
    pub static_maps: Vec<StaticMap>,
    pub health_path: Option<String>,
    pub ready_path: Option<String>,
    pub h11_max_incomplete_size: Option<usize>,
    pub http: HttpProtocol,
    pub ws: WsProtocol,
    pub quic_port: Option<u16>,
    pub metrics_path: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HttpProtocol {
    #[default]
    Auto,
    #[serde(alias = "h11", alias = "httptools")]
    H1,
    H2,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WsProtocol {
    #[default]
    Auto,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticMap {
    pub url_prefix: String,
    pub directory: PathBuf,
    pub expires: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LifespanMode {
    #[default]
    Auto,
    On,
    Off,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8000,
            uds: None,
            fd: None,
            workers: 1,
            reuse_port: false,
            threads: None,
            py_threads: 1,
            backlog: 2048,
            backpressure: Some(1024),
            blocking_threads: 512,
            root_path: String::new(),
            proxy_headers: false,
            forwarded_allow_ips: vec!["127.0.0.1".to_string(), "::1".to_string()],
            access_log: true,
            log_level: "info".to_string(),
            timeout_keep_alive: 5,
            timeout_graceful_shutdown: Some(30),
            limit_concurrency: None,
            limit_max_requests: None,
            ssl_certfile: None,
            ssl_keyfile: None,
            ssl_keyfile_password: None,
            ssl_ca_certs: None,
            ssl_ciphers: "TLSv1".to_string(),
            lifespan: LifespanMode::Auto,
            ws_max_size: 16_777_216,
            ws_max_queue: 32,
            ws_ping_interval: Some(20.0),
            ws_ping_timeout: Some(20.0),
            ws_per_message_deflate: true,
            server_header: true,
            date_header: true,
            extra_headers: Vec::new(),
            static_maps: Vec::new(),
            health_path: None,
            ready_path: None,
            h11_max_incomplete_size: None,
            http: HttpProtocol::Auto,
            ws: WsProtocol::Auto,
            quic_port: None,
            metrics_path: None,
        }
    }
}

impl ServerConfig {
    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn socket_addr(&self) -> Result<SocketAddr, std::net::AddrParseError> {
        format!("{}:{}", self.host, self.port).parse()
    }

    pub fn keep_alive_duration(&self) -> Duration {
        Duration::from_secs(self.timeout_keep_alive)
    }

    pub fn graceful_shutdown_duration(&self) -> Duration {
        Duration::from_secs(self.timeout_graceful_shutdown.unwrap_or(30))
    }

    pub fn is_ssl(&self) -> bool {
        self.ssl_certfile.is_some() && self.ssl_keyfile.is_some()
    }
}

use http::{Method, StatusCode, Version};
use std::net::SocketAddr;
use std::time::Instant;

pub struct AccessLogEntry {
    pub client: Option<SocketAddr>,
    pub method: Method,
    pub path: String,
    pub version: Version,
    pub status: StatusCode,
    pub started: Instant,
}

impl AccessLogEntry {
    pub fn format(&self) -> String {
        let client = self
            .client
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|| "-".to_string());
        let version = match self.version {
            Version::HTTP_11 => "HTTP/1.1",
            Version::HTTP_2 => "HTTP/2.0",
            Version::HTTP_10 => "HTTP/1.0",
            _ => "HTTP/?.?",
        };
        let status_phrase = self.status.canonical_reason().unwrap_or("");
        let elapsed_ms = format!("{:.2}", self.started.elapsed().as_secs_f64() * 1000.0);
        format!(
            r#"{client} - "{method} {path} {version}" {status} {phrase} ({elapsed_ms}ms)"#,
            client = client,
            method = self.method,
            path = self.path,
            version = version,
            status = self.status.as_u16(),
            phrase = status_phrase,
            elapsed_ms = elapsed_ms,
        )
    }
}

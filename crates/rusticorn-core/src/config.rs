use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use toml;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub timeout: u64,
    pub ssl_certificate: Option<PathBuf>,
    pub ssl_key: Option<PathBuf>,
    pub protocol: ServerProtocol,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ServerProtocol {
    #[default]
    Auto,
    Http1,
    Http2,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8000,
            timeout: 5,
            ssl_certificate: None,
            ssl_key: None,
            protocol: ServerProtocol::Auto,
        }
    }
}

impl ServerConfig {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn from_toml(toml: &str) -> Result<Self, toml::de::Error> {
        Ok(toml::from_str(toml)?)
    }

    pub fn is_ssl(&self) -> bool {
        self.ssl_certificate.is_some() && self.ssl_key.is_some()
    }
}

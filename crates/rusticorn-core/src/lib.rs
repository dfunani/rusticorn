//! Rusticorn core — pure Rust HTTP server components.

pub mod access_log;
pub mod config;
pub mod metrics;
pub mod proxy;
pub mod shutdown;
pub mod static_files;
pub mod tls;

use async_trait::async_trait;
use bytes::Bytes;
use http::{HeaderMap, Method, Uri, Version};
use std::net::SocketAddr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HandlerError {
    #[error("invalid ASGI message sequence: {0}")]
    InvalidMessage(String),

    #[error("application error: {0}")]
    Application(String),

    #[error("client disconnected")]
    Disconnected,

    #[error("timeout")]
    Timeout,
}

#[derive(Debug)]
pub enum ResponseOutcome {
    Completed,
    Upgraded,
}

pub type BodyStream = tokio::sync::mpsc::Receiver<BodyChunk>;

#[derive(Debug, Clone)]
pub struct BodyChunk {
    pub data: Bytes,
    pub more_body: bool,
}

pub type ResponseSender = tokio::sync::mpsc::Sender<ResponseEvent>;

#[derive(Debug)]
pub enum ResponseEvent {
    Start {
        status: u16,
        headers: HeaderMap,
    },
    Body {
        data: Bytes,
        more_body: bool,
    },
    PathSend {
        path: std::path::PathBuf,
    },
}

#[derive(Debug)]
pub struct RequestContext {
    pub method: Method,
    pub uri: Uri,
    pub version: Version,
    pub headers: HeaderMap,
    pub scheme: String,
    pub server: SocketAddr,
    pub client: Option<SocketAddr>,
    pub root_path: String,
    pub body_rx: BodyStream,
    pub response_tx: ResponseSender,
}

#[async_trait]
pub trait AsgiHandler: Send + Sync {
    async fn handle(&self, ctx: RequestContext) -> Result<ResponseOutcome, HandlerError>;
}

pub use config::ServerConfig;

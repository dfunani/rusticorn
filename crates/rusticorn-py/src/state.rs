use crate::lifespan::LifespanManager;
use pyo3::prelude::*;
use rusticorn_core::config::ServerConfig;
use rusticorn_core::metrics::Metrics;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct ServerState {
    pub config: ServerConfig,
    pub app: Py<PyAny>,
    pub lifespan: Arc<LifespanManager>,
    pub active_connections: Arc<AtomicUsize>,
    pub total_requests: Arc<AtomicU64>,
    pub metrics: Arc<Metrics>,
}

impl ServerState {
    pub fn new(config: ServerConfig, app: Py<PyAny>) -> Self {
        Self {
            config,
            app,
            lifespan: Arc::new(LifespanManager::new()),
            active_connections: Arc::new(AtomicUsize::new(0)),
            total_requests: Arc::new(AtomicU64::new(0)),
            metrics: Metrics::new(),
        }
    }

    pub fn acquire_connection(&self) -> bool {
        if let Some(limit) = self.config.backpressure {
            let current = self.active_connections.load(Ordering::SeqCst);
            if current >= limit {
                return false;
            }
        }
        self.active_connections.fetch_add(1, Ordering::SeqCst);
        self.sync_metrics();
        true
    }

    pub fn release_connection(&self) {
        self.active_connections.fetch_sub(1, Ordering::SeqCst);
        self.sync_metrics();
    }

    pub fn increment_requests(&self) -> bool {
        self.metrics.inc_requests();
        if let Some(max) = self.config.limit_max_requests {
            let current = self.total_requests.fetch_add(1, Ordering::SeqCst);
            if current >= max {
                return false;
            }
        } else {
            self.total_requests.fetch_add(1, Ordering::SeqCst);
        }
        true
    }

    pub fn sync_metrics(&self) {
        self.metrics
            .set_active_connections(self.active_connections.load(Ordering::SeqCst) as u64);
    }

    pub async fn wait_for_drain(&self, timeout: Duration) {
        let deadline = tokio::time::Instant::now() + timeout;
        while self.active_connections.load(Ordering::SeqCst) > 0 {
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            self.sync_metrics();
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

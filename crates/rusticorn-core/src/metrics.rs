//! Prometheus-style metrics exposition.

use parking_lot::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

pub struct Metrics {
    pub requests_total: AtomicU64,
    pub connections_active: AtomicU64,
    pub errors_total: AtomicU64,
    started_at: Mutex<Instant>,
}

impl Metrics {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            requests_total: AtomicU64::new(0),
            connections_active: AtomicU64::new(0),
            errors_total: AtomicU64::new(0),
            started_at: Mutex::new(Instant::now()),
        })
    }

    pub fn inc_requests(&self) {
        self.requests_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_errors(&self) {
        self.errors_total.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_active_connections(&self, n: u64) {
        self.connections_active.store(n, Ordering::Relaxed);
    }

    pub fn prometheus_text(&self) -> String {
        let uptime = self.started_at.lock().elapsed().as_secs_f64();
        format!(
            "# HELP rusticorn_requests_total Total HTTP requests processed\n\
             # TYPE rusticorn_requests_total counter\n\
             rusticorn_requests_total {}\n\
             # HELP rusticorn_connections_active Active connections\n\
             # TYPE rusticorn_connections_active gauge\n\
             rusticorn_connections_active {}\n\
             # HELP rusticorn_errors_total Total connection errors\n\
             # TYPE rusticorn_errors_total counter\n\
             rusticorn_errors_total {}\n\
             # HELP rusticorn_uptime_seconds Server uptime\n\
             # TYPE rusticorn_uptime_seconds gauge\n\
             rusticorn_uptime_seconds {:.3}\n",
            self.requests_total.load(Ordering::Relaxed),
            self.connections_active.load(Ordering::Relaxed),
            self.errors_total.load(Ordering::Relaxed),
            uptime,
        )
    }
}

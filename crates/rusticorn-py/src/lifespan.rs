use crate::bridge::{
    build_lifespan_scope, copy_state_to_scope, create_receive_channel, create_send_channel,
    lifespan_enabled, store_state_from_scope, LifespanState, ReceiveMessage, SendAction,
};
use crate::runtime::LoopContext;
use crate::scheduler::AsyncioScheduler;
use pyo3::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct LifespanManager {
    pub state: LifespanState,
    pub ready: Arc<AtomicBool>,
}

impl LifespanManager {
    pub fn new() -> Self {
        Self {
            state: Arc::new(parking_lot::RwLock::new(std::collections::HashMap::new())),
            ready: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub async fn run_lifespan(
    app: Py<PyAny>,
    loop_ctx: LoopContext,
    manager: Arc<LifespanManager>,
    enabled: bool,
    scheduler: Arc<AsyncioScheduler>,
) -> anyhow::Result<()> {
    if !enabled {
        manager.ready.store(true, Ordering::SeqCst);
        return Ok(());
    }

    let (recv, recv_tx) = create_receive_channel(4, loop_ctx.clone());
    let (send, mut send_rx) = create_send_channel(4, loop_ctx.clone());

    let coro = Python::with_gil(|py| -> PyResult<Py<PyAny>> {
        let scope = build_lifespan_scope(py, manager.state.clone())?;
        let recv_obj = Py::new(py, recv)?;
        let send_obj = Py::new(py, send)?;
        Ok(app.bind(py).call1((scope, recv_obj, send_obj))?.unbind())
    })?;

    recv_tx.send(ReceiveMessage::LifespanStartup).await.ok();

    let startup_fut = async {
        match send_rx.recv().await {
            Some(SendAction::LifespanStartupComplete) => Ok(()),
            Some(SendAction::LifespanStartupFailed { message }) => {
                anyhow::bail!("lifespan startup failed: {message}")
            }
            _ => anyhow::bail!("unexpected lifespan startup response"),
        }
    };

    tokio::select! {
        res = scheduler.run_coroutine(coro) => {
            res.map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        res = startup_fut => {
            res?;
        }
    }

    Python::with_gil(|py| {
        if let Ok(scope) = build_lifespan_scope(py, manager.state.clone()) {
            store_state_from_scope(&manager.state, &scope);
        }
        Ok::<(), PyErr>(())
    })?;

    manager.ready.store(true, Ordering::SeqCst);
    Ok(())
}

pub async fn shutdown_lifespan(
    app: Py<PyAny>,
    loop_ctx: LoopContext,
    manager: Arc<LifespanManager>,
    enabled: bool,
    scheduler: Arc<AsyncioScheduler>,
) -> anyhow::Result<()> {
    if !enabled {
        return Ok(());
    }

    let (recv, recv_tx) = create_receive_channel(4, loop_ctx.clone());
    let (send, mut send_rx) = create_send_channel(4, loop_ctx.clone());

    let coro = Python::with_gil(|py| -> PyResult<Py<PyAny>> {
        let scope = build_lifespan_scope(py, manager.state.clone())?;
        copy_state_to_scope(py, &scope, &manager.state)?;
        let recv_obj = Py::new(py, recv)?;
        let send_obj = Py::new(py, send)?;
        Ok(app.bind(py).call1((scope, recv_obj, send_obj))?.unbind())
    })?;

    recv_tx.send(ReceiveMessage::LifespanShutdown).await.ok();

    let shutdown_fut = async {
        match send_rx.recv().await {
            Some(SendAction::LifespanShutdownComplete) => Ok(()),
            Some(SendAction::LifespanShutdownFailed { message }) => {
                anyhow::bail!("lifespan shutdown failed: {message}")
            }
            _ => Ok(()),
        }
    };

    tokio::select! {
        res = scheduler.run_coroutine(coro) => {
            res.map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        res = shutdown_fut => {
            res?;
        }
    }

    Ok(())
}

pub fn check_lifespan(app: &Bound<'_, PyAny>, mode: rusticorn_core::config::LifespanMode) -> bool {
    lifespan_enabled(mode, app)
}

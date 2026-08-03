use crate::http_handler::{handle_http_request, is_websocket_upgrade, HttpResponse};
use crate::http3::serve_http3;
use crate::lifespan::{check_lifespan, run_lifespan, shutdown_lifespan};
use crate::scheduler::AsyncioScheduler;
use crate::state::ServerState;
use crate::websocket::handle_websocket_upgrade;
use hyper::body::Incoming;
use hyper::server::conn::{http1, http2};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto::Builder as AutoBuilder;
use parking_lot::Mutex;
use parking_lot::RwLock;
use pyo3::prelude::*;
use rusticorn_core::config::{HttpProtocol, ServerConfig, WsProtocol};
use rusticorn_core::shutdown::ShutdownSignal;
use rusticorn_core::tls::load_tls_config;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::sync::Semaphore;
use tokio_rustls::TlsAcceptor;
use tracing::{error, info, warn};

static GLOBAL_SHUTDOWN: OnceLock<Mutex<Option<ShutdownSignal>>> = OnceLock::new();

type SharedTls = Arc<RwLock<Option<TlsAcceptor>>>;

fn global_shutdown() -> &'static Mutex<Option<ShutdownSignal>> {
    GLOBAL_SHUTDOWN.get_or_init(|| Mutex::new(None))
}

pub fn register_shutdown(shutdown: ShutdownSignal) {
    *global_shutdown().lock() = Some(shutdown);
}

pub fn request_shutdown_signal() {
    if let Some(ref shutdown) = *global_shutdown().lock() {
        shutdown.trigger();
    }
}

pub async fn serve(app: Py<PyAny>, config: ServerConfig) -> anyhow::Result<()> {
    init_tracing(&config.log_level);

    let scheduler = Python::with_gil(|py| AsyncioScheduler::start(py))?;
    let loop_ctx = Python::with_gil(|py| scheduler.loop_context(py));

    let lifespan_enabled = Python::with_gil(|py| check_lifespan(app.bind(py), config.lifespan));

    let app_copy = Python::with_gil(|py| app.clone_ref(py));
    let state = Arc::new(ServerState::new(config.clone(), app_copy));

    run_lifespan(
        Python::with_gil(|py| app.clone_ref(py)),
        loop_ctx.clone(),
        state.lifespan.clone(),
        lifespan_enabled,
        scheduler.clone(),
    )
    .await?;

    let shutdown = ShutdownSignal::new();
    register_shutdown(shutdown.clone());

    let tls_holder: SharedTls = Arc::new(RwLock::new(if config.is_ssl() {
        let cert = config.ssl_certfile.as_ref().unwrap();
        let key = config.ssl_keyfile.as_ref().unwrap();
        let ca = config.ssl_ca_certs.as_deref();
        Some(TlsAcceptor::from(load_tls_config(
            cert,
            key,
            ca,
            config.http,
            config.ssl_keyfile_password.as_deref(),
        )?))
    } else {
        None
    }));

    let shutdown_clone = shutdown.clone();
    let tls_reload = tls_holder.clone();
    let reload_config = config.clone();
    tokio::spawn(async move {
        if let Err(e) = listen_for_signals(shutdown_clone, tls_reload, reload_config).await {
            warn!("signal handler error: {e}");
        }
    });

    let listener = bind_listener(&config).await?;
    let server_addr = listener.local_addr().unwrap_or_else(|| {
        config
            .socket_addr()
            .unwrap_or_else(|_| "127.0.0.1:8000".parse().unwrap())
    });

    let concurrency = config.limit_concurrency.map(|n| Arc::new(Semaphore::new(n)));
    let h11_max_incomplete = config.h11_max_incomplete_size;

    info!(
        "Rusticorn running on {} (press Ctrl+C to quit)",
        format_addr(&config, Some(server_addr))
    );

    if config.quic_port.is_some() {
        let h3_state = state.clone();
        let h3_config = config.clone();
        let h3_scheduler = scheduler.clone();
        let h3_loop = loop_ctx.clone();
        let h3_shutdown = shutdown.clone();
        tokio::spawn(async move {
            if let Err(e) = serve_http3(h3_state, h3_config, h3_scheduler, h3_loop, h3_shutdown).await
            {
                error!("HTTP/3 server error: {e}");
            }
        });
    }

    loop {
        if shutdown.is_shutting_down() {
            break;
        }

        let accept_result = tokio::select! {
            res = listener.accept() => res,
            _ = shutdown.notified() => break,
        };

        let (stream, client_addr) = match accept_result {
            Ok(v) => v,
            Err(e) => {
                error!("accept error: {e}");
                continue;
            }
        };

        if !state.increment_requests() {
            warn!("max requests reached, shutting down");
            shutdown.trigger();
            break;
        }

        let permit = if let Some(ref sem) = concurrency {
            match sem.clone().try_acquire_owned() {
                Ok(p) => Some(p),
                Err(_) => {
                    tokio::spawn(async move {
                        if let AcceptedStream::Tcp(mut tcp) = stream {
                            use tokio::io::AsyncWriteExt;
                            let _ = tcp
                                .write_all(
                                    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 19\r\nConnection: close\r\n\r\nService Unavailable",
                                )
                                .await;
                        }
                    });
                    continue;
                }
            }
        } else {
            None
        };

        if !state.acquire_connection() {
            warn!("backpressure limit reached");
            continue;
        }

        let state = state.clone();
        let loop_ctx = loop_ctx.clone();
        let scheduler = scheduler.clone();
        let tls = tls_holder.clone();
        let keep_alive = config.keep_alive_duration();
        let conn_mode = connection_mode(config.http, tls.read().is_some());
        let conn_state = state.clone();

        let ws_enabled = config.ws != WsProtocol::None;

        tokio::spawn(async move {
            let _permit = permit;

            let service = service_fn(move |req: hyper::Request<Incoming>| {
                let state = state.clone();
                let loop_ctx = loop_ctx.clone();
                let scheduler = scheduler.clone();
                async move {
                    if ws_enabled && is_websocket_upgrade(&req) {
                        handle_websocket_upgrade(
                            req,
                            state,
                            server_addr,
                            Some(client_addr),
                            loop_ctx,
                            scheduler,
                        )
                        .await
                    } else {
                        handle_http_request(
                            req,
                            state,
                            server_addr,
                            Some(client_addr),
                            loop_ctx,
                            scheduler,
                        )
                        .await
                    }
                }
            });

            let result = match stream {
                AcceptedStream::Tcp(tcp) => {
                    serve_tcp(
                        tcp,
                        Some(tls),
                        conn_mode,
                        keep_alive,
                        h11_max_incomplete,
                        service,
                    )
                    .await
                }
                AcceptedStream::Unix(unix) => {
                    serve_unix(
                        unix,
                        Some(tls),
                        conn_mode,
                        keep_alive,
                        h11_max_incomplete,
                        service,
                    )
                    .await
                }
            };

            if let Err(e) = result {
                if !matches!(e.downcast_ref::<hyper::Error>(), Some(he) if he.is_closed()) {
                    error!("connection error: {e}");
                    conn_state.metrics.inc_errors();
                }
            }

            conn_state.release_connection();
        });
    }

    info!("Draining active connections...");
    state
        .wait_for_drain(config.graceful_shutdown_duration())
        .await;

    shutdown_lifespan(
        app,
        loop_ctx,
        state.lifespan.clone(),
        lifespan_enabled,
        scheduler,
    )
    .await?;

    info!("Rusticorn shutdown complete");
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum ConnectionMode {
    Http1Only,
    Http2Only,
    Auto,
}

fn connection_mode(http: HttpProtocol, has_tls: bool) -> ConnectionMode {
    match (http, has_tls) {
        (HttpProtocol::H1, _) => ConnectionMode::Http1Only,
        (HttpProtocol::H2, false) => ConnectionMode::Http2Only,
        (HttpProtocol::H2, true) | (HttpProtocol::Auto, true) => ConnectionMode::Auto,
        (HttpProtocol::Auto, false) => ConnectionMode::Http1Only,
    }
}

async fn serve_connection<I, Svc>(
    io: I,
    mode: ConnectionMode,
    keep_alive: std::time::Duration,
    h11_max_incomplete: Option<usize>,
    service: Svc,
) -> anyhow::Result<()>
where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    Svc: hyper::service::Service<
            hyper::Request<Incoming>,
            Response = HttpResponse,
            Error = hyper::Error,
        > + Send
        + 'static,
    Svc::Future: Send + 'static,
{
    match mode {
        ConnectionMode::Http1Only => {
            let mut builder = http1::Builder::new();
            builder
                .timer(TokioTimer::new())
                .keep_alive(true)
                .header_read_timeout(keep_alive);
            if let Some(max) = h11_max_incomplete {
                builder.max_buf_size(max);
            }
            builder
                .serve_connection(TokioIo::new(io), service)
                .with_upgrades()
                .await?;
        }
        ConnectionMode::Http2Only => {
            http2::Builder::new(TokioExecutor::new())
                .serve_connection(TokioIo::new(io), service)
                .await?;
        }
        ConnectionMode::Auto => {
            let mut auto = AutoBuilder::new(TokioExecutor::new());
            auto.http1()
                .timer(TokioTimer::new())
                .keep_alive(true)
                .header_read_timeout(keep_alive);
            if let Some(max) = h11_max_incomplete {
                auto.http1().max_buf_size(max);
            }
            auto.serve_connection_with_upgrades(TokioIo::new(io), service)
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
    }
    Ok(())
}

async fn serve_tcp<Svc>(
    tcp: TcpStream,
    tls: Option<SharedTls>,
    mode: ConnectionMode,
    keep_alive: std::time::Duration,
    h11_max_incomplete: Option<usize>,
    service: Svc,
) -> anyhow::Result<()>
where
    Svc: hyper::service::Service<
            hyper::Request<Incoming>,
            Response = HttpResponse,
            Error = hyper::Error,
        > + Send
        + 'static,
    Svc::Future: Send + 'static,
{
    if let Some(holder) = tls {
        let acceptor = holder.read().clone();
        if let Some(acc) = acceptor {
            let tls_stream = match acc.accept(tcp).await {
                Ok(s) => s,
                Err(e) => {
                    error!("TLS handshake error: {e}");
                    return Ok(());
                }
            };
            return serve_connection(
                tls_stream,
                mode,
                keep_alive,
                h11_max_incomplete,
                service,
            )
            .await;
        }
    }
    serve_connection(tcp, mode, keep_alive, h11_max_incomplete, service).await
}

async fn serve_unix<Svc>(
    unix: UnixStream,
    tls: Option<SharedTls>,
    mode: ConnectionMode,
    keep_alive: std::time::Duration,
    h11_max_incomplete: Option<usize>,
    service: Svc,
) -> anyhow::Result<()>
where
    Svc: hyper::service::Service<
            hyper::Request<Incoming>,
            Response = HttpResponse,
            Error = hyper::Error,
        > + Send
        + 'static,
    Svc::Future: Send + 'static,
{
    if let Some(holder) = tls {
        let acceptor = holder.read().clone();
        if let Some(acc) = acceptor {
            let tls_stream = match acc.accept(unix).await {
                Ok(s) => s,
                Err(e) => {
                    error!("TLS handshake error: {e}");
                    return Ok(());
                }
            };
            return serve_connection(
                tls_stream,
                mode,
                keep_alive,
                h11_max_incomplete,
                service,
            )
            .await;
        }
    }
    serve_connection(unix, mode, keep_alive, h11_max_incomplete, service).await
}

enum UnifiedListener {
    Tcp(TcpListener),
    Unix(UnixListener),
}

enum AcceptedStream {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl UnifiedListener {
    async fn accept(&self) -> anyhow::Result<(AcceptedStream, SocketAddr)> {
        match self {
            UnifiedListener::Tcp(l) => {
                let (stream, addr) = l.accept().await?;
                stream.set_nodelay(true)?;
                Ok((AcceptedStream::Tcp(stream), addr))
            }
            UnifiedListener::Unix(l) => {
                let (stream, _) = l.accept().await?;
                Ok((
                    AcceptedStream::Unix(stream),
                    "127.0.0.1:0".parse().unwrap(),
                ))
            }
        }
    }

    fn local_addr(&self) -> Option<SocketAddr> {
        match self {
            UnifiedListener::Tcp(l) => l.local_addr().ok(),
            UnifiedListener::Unix(_) => None,
        }
    }
}

async fn bind_listener(config: &ServerConfig) -> anyhow::Result<UnifiedListener> {
    if let Some(ref uds) = config.uds {
        let _ = std::fs::remove_file(uds);
        Ok(UnifiedListener::Unix(UnixListener::bind(uds)?))
    } else if let Some(fd) = config.fd {
        #[cfg(unix)]
        {
            use std::os::unix::io::FromRawFd;
            let std_listener =
                unsafe { std::net::TcpListener::from_raw_fd(fd) };
            std_listener.set_nonblocking(true)?;
            let listener = TcpListener::from_std(std_listener)?;
            Ok(UnifiedListener::Tcp(listener))
        }
        #[cfg(windows)]
        {
            use std::net::TcpListener as StdTcpListener;
            use std::os::windows::io::FromRawSocket;
            let std_listener = unsafe { StdTcpListener::from_raw_socket(fd as _) };
            std_listener.set_nonblocking(true)?;
            let listener = TcpListener::from_std(std_listener)?;
            Ok(UnifiedListener::Tcp(listener))
        }
        #[cfg(not(any(unix, windows)))]
        {
            anyhow::bail!("fd binding not supported on this platform");
        }
    } else {
        let addr = config.socket_addr()?;
        let socket = socket2::Socket::new(
            if addr.is_ipv4() {
                socket2::Domain::IPV4
            } else {
                socket2::Domain::IPV6
            },
            socket2::Type::STREAM,
            Some(socket2::Protocol::TCP),
        )?;
        socket.set_reuse_address(true)?;
        #[cfg(all(unix, not(target_os = "solaris")))]
        if config.reuse_port {
            if let Err(e) = socket.set_reuse_port(true) {
                warn!("SO_REUSEPORT unavailable: {e}");
            }
        }
        socket.bind(&addr.into())?;
        socket.listen(config.backlog as i32)?;
        socket.set_nonblocking(true)?;
        let listener = TcpListener::from_std(socket.into())?;
        Ok(UnifiedListener::Tcp(listener))
    }
}

fn format_addr(config: &ServerConfig, addr: Option<SocketAddr>) -> String {
    if let Some(ref uds) = config.uds {
        return format!("unix:{}", uds.display());
    }
    addr.map(|a| a.to_string())
        .unwrap_or_else(|| format!("{}:{}", config.host, config.port))
}

fn init_tracing(level: &str) {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(format!("rusticorn={level},info"))
        .with_target(false)
        .try_init();
}

#[cfg(unix)]
async fn listen_for_signals(
    shutdown: ShutdownSignal,
    tls: SharedTls,
    config: ServerConfig,
) -> anyhow::Result<()> {
    use tokio::signal::unix::{signal, SignalKind};

    let mut sigterm = signal(SignalKind::terminate())?;
    let mut sigint = signal(SignalKind::interrupt())?;
    let mut sighup = signal(SignalKind::hangup())?;

    loop {
        tokio::select! {
            _ = sigterm.recv() => {
                info!("SIGTERM received, shutting down");
                shutdown.trigger();
                break;
            }
            _ = sigint.recv() => {
                info!("SIGINT received, shutting down");
                shutdown.trigger();
                break;
            }
            _ = sighup.recv() => {
                if config.is_ssl() {
                    match reload_tls_acceptor(&config) {
                        Ok(acceptor) => {
                            *tls.write() = Some(acceptor);
                            info!("TLS certificates reloaded (SIGHUP)");
                        }
                        Err(e) => warn!("TLS certificate reload failed: {e}"),
                    }
                } else {
                    info!("SIGHUP received (no TLS configured)");
                }
            }
        }
    }
    Ok(())
}

fn reload_tls_acceptor(config: &ServerConfig) -> anyhow::Result<TlsAcceptor> {
    let cert = config
        .ssl_certfile
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("ssl_certfile not configured"))?;
    let key = config
        .ssl_keyfile
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("ssl_keyfile not configured"))?;
    Ok(TlsAcceptor::from(load_tls_config(
        cert,
        key,
        config.ssl_ca_certs.as_deref(),
        config.http,
        config.ssl_keyfile_password.as_deref(),
    )?))
}

#[cfg(not(unix))]
async fn listen_for_signals(
    shutdown: ShutdownSignal,
    _tls: SharedTls,
    _config: ServerConfig,
) -> anyhow::Result<()> {
    tokio::signal::ctrl_c().await?;
    info!("Ctrl+C received, shutting down");
    shutdown.trigger();
    Ok(())
}

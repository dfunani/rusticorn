# Rusticorn — Design & Implementation Plan

> **Rusticorn** is a production-grade ASGI web server for Python, implemented in Rust.
> It targets parity with [Uvicorn](https://www.uvicorn.org/) and [Hypercorn](https://hypercorn.readthedocs.io/) while leveraging Rust's performance, memory safety, and predictable concurrency for the I/O layer.

---

## Documentation

| Doc | Audience |
|-----|----------|
| [README.md](../README.md) | Users — quick start, CLI, features |
| [TUTORIAL.md](TUTORIAL.md) | Learners — rebuild from scratch step by step |
| [PYPI.md](PYPI.md) | Maintainers — publish wheels to PyPI |
| **This file (DESIGN.md)** | Architects — full design rationale |

## Implementation status (v0.1.0)

The following phases from this document are **implemented** in the current codebase:

| Phase / Feature | Status |
|-----------------|--------|
| HTTP/1.1 ASGI | ✅ Done |
| Lifespan protocol | ✅ Done |
| WebSocket | ✅ Done |
| TLS (rustls) | ✅ Done |
| HTTP/2 over TLS (ALPN) | ✅ Done |
| Multi-worker, reload | ✅ Done |
| Static files, health/ready | ✅ Done |
| Integration tests (HTTP, FastAPI, HTTP/2) | ✅ Done |
| HTTP/3 (QUIC) | ✅ Experimental (`--quic-port`) |
| OpenTelemetry / metrics | 🔜 Not started |

For hands-on implementation details, prefer [TUTORIAL.md](TUTORIAL.md). This document remains the architectural reference and long-term roadmap.

---

## Table of Contents

1. [Executive Summary](#1-executive-summary)
2. [Goals & Non-Goals](#2-goals--non-goals)
3. [Competitive Landscape](#3-competitive-landscape)
4. [High-Level Architecture](#4-high-level-architecture)
5. [ASGI Protocol Implementation](#5-asgi-protocol-implementation)
6. [Rust ↔ Python Bridge](#6-rust--python-bridge)
7. [Runtime & Concurrency Model](#7-runtime--concurrency-model)
8. [Protocol Stack](#8-protocol-stack)
9. [Project Structure](#9-project-structure)
10. [Crate Breakdown](#10-crate-breakdown)
11. [Configuration System](#11-configuration-system)
12. [CLI & Python API](#12-cli--python-api)
13. [Production Features](#13-production-features)
14. [Observability](#14-observability)
15. [Security](#15-security)
16. [Testing Strategy](#16-testing-strategy)
17. [Performance Targets](#17-performance-targets)
18. [Implementation Phases](#18-implementation-phases)
19. [Risk Register](#19-risk-register)
20. [Open Questions](#20-open-questions)

---

## 1. Executive Summary

Rusticorn is a hybrid Rust/Python server:

| Layer | Language | Responsibility |
|-------|----------|----------------|
| CLI & config | Python | Developer-facing API, app loading, uvicorn-compatible entry points |
| ASGI bridge | Rust (PyO3) | Scope construction, receive/send channels, coroutine scheduling |
| I/O & protocols | Rust | HTTP/1.1, HTTP/2, WebSocket, TLS, static files, connection management |
| Application | Python | User ASGI app (FastAPI, Starlette, Django async, etc.) |

The core insight (validated by [Granian](https://github.com/emmett-framework/granian)): **keep Python where frameworks live, Rust where bytes move**. Rusticorn differentiates by prioritizing **ASGI-first design**, **uvicorn API compatibility**, and **production operability** (graceful shutdown, health checks, structured metrics, zero-config TLS).

---

## 2. Goals & Non-Goals

### Goals

- **ASGI 3.0 compliant** — HTTP, WebSocket, Lifespan (spec versions `2.4` for HTTP, `2.4` for WebSocket, `2.0` for Lifespan)
- **Drop-in uvicorn replacement** for common deployments (`rusticorn main:app --host 0.0.0.0 --port 8000`)
- **Production ready** — multi-worker, graceful shutdown, TLS, backpressure, connection limits, structured logging
- **High throughput** — Rust I/O stack (Tokio + Hyper + rustls), minimal GIL contention
- **Framework agnostic** — FastAPI, Starlette, Django 4+, Quart, Sanic (ASGI mode), raw ASGI apps
- **Cross-platform wheels** — Linux (glibc/musl), macOS (x86_64/arm64), Windows via maturin/CI
- **Python 3.10+** initially; free-threaded Python (3.13t) support in Phase 6

### Non-Goals (v1)

- WSGI support (Granian already covers this; Rusticorn is ASGI-only)
- Custom application protocol (no RSGI equivalent in v1)
- Full uvicorn internal API compatibility (`uvicorn.protocols.*` etc.)
- ASGI extensions beyond `pathsend` and `trace` (defer `http.response.debug`, etc.)
- Built-in process manager replacing Gunicorn (provide worker model + Gunicorn worker class instead)

---

## 3. Competitive Landscape

| Feature | Uvicorn | Hypercorn | Granian | **Rusticorn (target)** |
|---------|---------|-----------|---------|------------------------|
| Core language | Python | Python | Rust + Python | Rust + Python |
| HTTP/1.1 | ✅ | ✅ | ✅ | ✅ Phase 1 |
| HTTP/2 | ❌ | ✅ | ✅ | ✅ Phase 4 |
| WebSocket | ✅ | ✅ | ✅ | ✅ Phase 3 |
| Lifespan | ✅ | ✅ | ✅ | ✅ Phase 2 |
| TLS | ✅ (stdlib) | ✅ | ✅ (rustls) | ✅ Phase 5 |
| uvicorn CLI compat | — | partial | partial | ✅ primary goal |
| Structured metrics | ❌ | ❌ | limited | ✅ Phase 6 |
| OpenTelemetry | ❌ | ❌ | ❌ | ✅ Phase 7 |

**Rusticorn positioning:** "Uvicorn's ergonomics, Granian's performance, Hypercorn's protocol breadth — with first-class production ops."

---

## 4. High-Level Architecture

```
┌───────────────────────────────────────────────────────────────────────────┐
│                         User Application                                  │
│              FastAPI / Starlette / Django / raw ASGI                      │
└───────────────────────────────────────────────────────────────────────────┘
                                    ▲
                          app(scope, receive, send)
                                    │
┌───────────────────────────────────────────────────────────────────────────┐
│                      ASGI Bridge (rusticorn-py)                           │
│  ┌─────────────┐  ┌───────────────┐  ┌──────────────┐  ┌────────────────┐ │
│  │ ScopeBuilder│  │ ReceiveChannel│  │ SendChannel  │  │ LifespanTask   │ │
│  │  (PyDict)   │  │  (Py callable)│  │ (Py callable)│  │  (sibling task)│ │
│  └─────────────┘  └───────────────┘  └──────────────┘  └────────────────┘ │
│  ┌──────────────────────────────────────────────────────────────────────┐ │
│  │              CallbackScheduler + pyo3-async-runtimes                 │ │
│  └──────────────────────────────────────────────────────────────────────┘ │
└───────────────────────────────────────────────────────────────────────────┘
                                    ▲
                          ConnectionHandle per request/WS
                                    │
┌───────────────────────────────────────────────────────────────────────────┐
│                      Server Core (rusticorn-core)                         │
│  ┌──────────┐ ┌────────────┐ ┌────────────┐ ┌────────────┐ ┌────────────┐ │
│  │  Server  │ │  Listener  │ │  Protocol  │ │   TLS      │ │ Shutdown   │ │
│  │ Lifecycle│ │  Manager   │ │  Factory   │ │ Terminator │ │ Coordinator│ │
│  └──────────┘ └────────────┘ └────────────┘ └────────────┘ └────────────┘ │
│  ┌──────────┐ ┌────────────┐ ┌─────────────┐ ┌──────────┐ ┌─────────────┐ │
│  │ HTTP/1.1 │ │   HTTP/2   │ │ WebSocket   │ │  Static  │ │ Backpressure│ │
│  │ (Hyper)  │ │ (Hyper h2) │ │(tungstenite)│ │  Files   │ │   Gate      │ │
│  └──────────┘ └────────────┘ └─────────────┘ └──────────┘ └─────────────┘ │
│  ┌──────────────────────────────────────────────────────────────────────┐ │
│  │                    Tokio Runtime (multi-thread)                      │ │
│  └──────────────────────────────────────────────────────────────────────┘ │
└───────────────────────────────────────────────────────────────────────────┘
                                    ▲
                              TCP / Unix socket
                                    │
                              ┌───────────┐
                              │  Clients  │
                              └───────────┘
```

### Request Flow (HTTP)

```
1. Tokio accepts TCP connection
2. TLS handshake (if enabled) via rustls
3. Protocol detector chooses HTTP/1.1 or HTTP/2
4. Hyper parses request → RequestParts stored in Rust
5. ScopeBuilder creates Python dict from RequestParts
6. ReceiveChannel created (body streaming via mpsc)
7. SendChannel created (response events → Hyper response builder)
8. CallbackScheduler spawns Python coroutine: await app(scope, receive, send)
9. Bridge loops:
   - Python calls receive() → Rust dequeues http.request / http.disconnect
   - Python calls send({type: http.response.start}) → Rust sends headers
   - Python calls send({type: http.response.body}) → Rust streams body
10. Connection kept alive (HTTP/1.1) or new stream (HTTP/2)
11. On completion, connection returned to pool or closed
```

---

## 5. ASGI Protocol Implementation

### 5.1 HTTP Connection Scope

Built for every HTTP request per [ASGI HTTP spec](https://asgi.readthedocs.io/en/latest/specs/www.html):

```python
{
    "type": "http",
    "asgi": {"version": "3.0", "spec_version": "2.4"},
    "http_version": "1.1",  # or "2"
    "method": "GET",
    "scheme": "https",
    "path": "/api/users",
    "raw_path": b"/api/users",
    "query_string": b"limit=10",
    "root_path": "",           # from --root-path
    "headers": [(b"host", b"example.com"), ...],
    "server": ("127.0.0.1", 8000),
    "client": ("10.0.0.1", 54321),  # optional
    "state": {...},            # copy of lifespan state (Phase 2+)
    "extensions": {...},       # optional: "http.response.debug", etc.
}
```

**Rust implementation:** `ScopeBuilder` struct with zero-copy header iteration where possible. Headers converted to `Vec<(Py<PyBytes>, Py<PyBytes>)>` only when crossing the Python boundary.

### 5.2 HTTP Events

#### Server → Application (receive)

| Event | When |
|-------|------|
| `http.request` | Initial headers parsed; body may be partial or empty |
| `http.disconnect` | Client disconnected mid-request |

#### Application → Server (send)

| Event | When |
|-------|------|
| `http.response.start` | Status + headers; triggers response start |
| `http.response.body` | Body chunk; empty body + `more_body=false` completes response |
| `http.response.pathsend` | Extension: send file by path (Phase 6) |

**Validation rules (server-side):**
- First send must be `http.response.start`
- `http.response.body` only after start
- Malformed sequences → log + 500 + close connection
- Enforce `more_body` semantics strictly

### 5.3 WebSocket (Phase 3)

Scope type `"websocket"` with subprotocols, extensions, and origin headers.

Events:
- `websocket.connect` → `websocket.accept` / `websocket.close` / `websocket.http.response.start` (deny)
- `websocket.receive` (text/binary bytes)
- `websocket.send`
- `websocket.disconnect`

Rust handles: PING/PONG, fragmentation, close handshake per spec.

### 5.4 Lifespan (Phase 2)

Sibling task model (same as uvicorn):

```
Server startup:
  1. Bind sockets
  2. Spawn LifespanTask
  3. Send lifespan.startup → wait for lifespan.startup.complete
  4. Begin accepting connections

Server shutdown:
  1. Stop accepting
  2. Drain active connections (timeout)
  3. Send lifespan.shutdown → wait for lifespan.shutdown.complete
  4. Exit
```

**Lifespan modes:** `auto`, `on`, `off` (match uvicorn).

**State propagation:** `Arc<RwLock<LifespanState>>` in Rust; shallow copy into each HTTP/WS scope's `state` dict.

---

## 6. Rust ↔ Python Bridge

### 6.1 Technology Choices

| Component | Choice | Rationale |
|-----------|--------|-----------|
| Python embedding | **PyO3 0.23+** | Mature, `#![pyclass]`, GIL management |
| Async interop | **pyo3-async-runtimes** (tokio feature) | TaskLocals, scope, into_future |
| Build / packaging | **maturin** | Standard for PyO3 projects |
| Message passing | **tokio::sync::mpsc** | Bounded channels for backpressure |

### 6.2 CallbackScheduler

Central bridge component (inspired by Granian, refined for Rusticorn):

```rust
pub struct CallbackScheduler {
    event_loop: Py<PyAny>,
    task_locals: TaskLocals,
    py_thread_pool: BlockingRunner,  // dedicated pool for GIL work
}

impl CallbackScheduler {
    /// Schedule a Python coroutine; returns a Rust Future
    pub fn call_asgi_app(
        &self,
        app: Py<PyAny>,
        scope: Py<PyDict>,
        receive: Py<PyAny>,
        send: Py<PyAny>,
    ) -> impl Future<Output = Result<(), AsgiError>>;

    /// Schedule receive() call from Python side
    pub fn poll_receive(&self, channel: &ReceiveChannel) -> ...;

    /// Schedule send(event) call handling
    pub fn handle_send(&self, channel: &SendChannel, event: Py<PyDict>) -> ...;
}
```

**GIL strategy:**
- Hold GIL only for Python dict construction and coroutine stepping
- Release GIL during all socket I/O and Hyper operations
- Never call blocking Python from Tokio worker threads without `spawn_blocking` or dedicated py pool

### 6.3 ReceiveChannel (Python callable)

```python
# Exposed to ASGI app as async def receive() -> dict
```

Rust side:
```rust
pub struct ReceiveChannel {
    rx: mpsc::Receiver<ReceiveEvent>,
    disconnect_sent: AtomicBool,
}

enum ReceiveEvent {
    Request { body: Bytes, more_body: bool },
    Disconnect,
}
```

When Hyper reads body chunks → push `ReceiveEvent::Request` to channel.
On client disconnect → push `Disconnect` once.

### 6.4 SendChannel (Python callable)

```python
# Exposed as async def send(message: dict) -> None
```

Rust side parses `message["type"]` and drives Hyper response state machine:

```rust
enum SendEvent {
    ResponseStart { status: u16, headers: HeaderMap },
    ResponseBody { body: Bytes, more_body: bool },
    PathSend { path: PathBuf },  // extension
}
```

### 6.5 Error Handling

| Error | Behavior |
|-------|----------|
| Python exception in app | Log traceback, send 500 if response not started, close connection |
| Invalid ASGI message | Log, close connection |
| Timeout waiting for receive/send | Configurable; default 60s for body, close connection |
| Event loop closed | Graceful worker shutdown |

---

## 7. Runtime & Concurrency Model

### 7.1 Process Models

#### Model A: Single Process, Multi-Thread (default for dev)

```
Main Process
├── Main thread: Python CLI, signal handling
├── Tokio runtime (N worker threads)
│   └── Accept loop + connection tasks
└── Python thread pool (M threads for ASGI coroutines)
    └── One asyncio event loop per worker thread (Phase 1)
```

#### Model B: Multi-Process Workers (production)

```
Supervisor (Python or Rust)
├── Worker 1 (process) — own Tokio + own Python interpreter + own event loop
├── Worker 2 (process)
└── Worker N (process)
```

Socket sharing via `SO_REUSEPORT` (Linux/macOS) or pre-bound FD passing (Gunicorn-style).

#### Model C: Free-Threaded Python 3.13t (Phase 6)

Single process, shared interpreter, thread-per-worker — no GIL contention on I/O.

### 7.2 Thread / Pool Sizing

| Parameter | Default | Env Var | Description |
|-----------|---------|---------|-------------|
| `workers` | 1 | `RUSTICORN_WORKERS` | Process count |
| `threads` | `#cpus` | `RUSTICORN_THREADS` | Tokio worker threads per process |
| `py-threads` | 1 | `RUSTICORN_PY_THREADS` | Python executor threads per worker |
| `backlog` | 2048 | `RUSTICORN_BACKLOG` | TCP listen backlog |
| `backpressure` | 1024 | `RUSTICORN_BACKPRESSURE` | Max concurrent connections per worker |
| `blocking-threads` | 512 | `RUSTICORN_BLOCKING_THREADS` | Tokio blocking pool (file I/O) |

### 7.3 Event Loop Ownership

**Critical invariant:** The asyncio event loop that runs the lifespan task MUST be the same loop that runs connection handlers (ASGI spec requirement for `state` sharing).

Per-worker architecture:
```
Worker Thread:
  asyncio.new_event_loop()
  ├── Lifespan coroutine (long-lived)
  └── For each connection: create_task(handle_connection(...))
```

Rust Tokio runs on separate threads; `CallbackScheduler` posts work to the correct Python loop via `call_soon_threadsafe`.

---

## 8. Protocol Stack

### 8.1 HTTP/1.1 (Phase 1)

- **hyper** 1.x with `http1` feature
- Keep-alive via Hyper connection pooling
- Expect: 100-continue support
- Chunked transfer encoding (automatic via Hyper)
- Request body size limits (`--limit-max-requests`, `--limit-concurrency`)

### 8.2 HTTP/2 (Phase 4)

- **hyper** with `http2` feature
- ALPN negotiation via rustls (`h2`, `http/1.1`)
- Server push: not in v1 (deprecated in browsers)
- Stream-level concurrency limits
- Graceful GOAWAY on shutdown

### 8.3 WebSocket (Phase 3)

- **hyper** upgrade + **tokio-tungstenite** or **fastwebsockets**
- Permessage-deflate: optional extension
- Max message size configurable
- Idle timeout + auto PING

### 8.4 TLS (Phase 5)

- **rustls** (pure Rust, no OpenSSL dependency)
- Certificate hot-reload via SIGHUP or file watcher
- mTLS optional (client cert verification)
- Minimum TLS 1.2, prefer TLS 1.3

### 8.5 Static Files (Phase 6)

Direct static file serving (bypass Python):
```
--static-map /static:/var/www/static
```
Uses `sendfile` on Linux, `AsyncRead` elsewhere. Supports Range, ETag, Cache-Control.

---

## 9. Project Structure

```
rusticorn/
├── Cargo.toml                    # Workspace root
├── pyproject.toml                # Python package (maturin)
├── README.md
├── LICENSE
├── docs/
│   ├── DESIGN.md                 # This document
│   ├── ARCHITECTURE.md           # Detailed component docs (Phase 0)
│   ├── ASGI_COMPLIANCE.md        # Spec checklist
│   └── DEPLOYMENT.md             # Production guide
├── crates/
│   ├── rusticorn-core/           # Pure Rust server (no PyO3)
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── server.rs         # Server lifecycle
│   │       ├── listener.rs       # TCP/UDS binding
│   │       ├── config.rs         # ServerConfig
│   │       ├── protocol/
│   │       │   ├── mod.rs
│   │       │   ├── http1.rs
│   │       │   ├── http2.rs
│   │       │   └── websocket.rs
│   │       ├── tls.rs
│   │       ├── shutdown.rs
│   │       ├── static_files.rs
│   │       └── metrics.rs
│   └── rusticorn-py/             # PyO3 extension + ASGI bridge
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs            # #[pymodule] _rusticorn
│           ├── bridge/
│           │   ├── mod.rs
│           │   ├── scope.rs      # ScopeBuilder
│           │   ├── receive.rs    # ReceiveChannel
│           │   ├── send.rs       # SendChannel
│           │   └── lifespan.rs
│           ├── scheduler.rs      # CallbackScheduler
│           ├── worker.rs         # ASGIWorker
│           └── runtime.rs        # RuntimeWrapper
├── python/
│   └── rusticorn/
│       ├── __init__.py
│       ├── __main__.py           # python -m rusticorn
│       ├── main.py               # CLI entry (click/typer)
│       ├── config.py             # Config dataclass
│       ├── server.py             # Server class
│       ├── workers.py            # Multi-process supervisor
│       ├── importers.py          # App loading (module:attr, factory)
│       ├── logging.py            # Structured logging setup
│       ├── _types.py             # Type stubs
│       └── py.typed
├── tests/
│   ├── integration/
│   │   ├── test_http.py          # ASGI compliance tests
│   │   ├── test_websocket.py
│   │   ├── test_lifespan.py
│   │   └── test_frameworks.py    # FastAPI, Starlette smoke tests
│   └── benchmarks/
│       └── bench_http.py         # wrk/hey scripts
└── scripts/
    ├── run-tests.sh
    └── build-wheels.sh
```

---

## 10. Crate Breakdown

### 10.1 `rusticorn-core`

Pure Rust, testable without Python. Defines a trait-based boundary:

```rust
/// Application handler trait — implemented by rusticorn-py
#[async_trait]
pub trait AsgiHandler: Send + Sync {
    async fn handle(
        &self,
        request: RequestContext,
    ) -> Result<ResponseOutcome, HandlerError>;
}

pub struct RequestContext {
    pub parts: Parts,
    pub body_rx: BodyStream,
    pub response_tx: ResponseSender,
    pub scope_extensions: Extensions,
}
```

This allows:
- Unit testing HTTP parsing without Python
- Future non-Python handlers (unlikely but clean)
- Fuzz testing protocol layer

### 10.2 `rusticorn-py`

Implements `AsgiHandler` by delegating to Python coroutines.

PyO3 exports:
```python
import _rusticorn

_rusticorn.Server(config_dict)      # Main server instance
_rusticorn.ASGIWorker(app, config)  # Worker for multi-process
_rusticorn.CallbackScheduler()    # Internal
_rusticorn.version()                # Rust crate version
```

---

## 11. Configuration System

### 11.1 Config Object (Python)

Mirror uvicorn's `Config` dataclass:

```python
@dataclass
class Config:
    app: str | Callable[..., Any]
    host: str = "127.0.0.1"
    port: int = 8000
    uds: str | None = None
    fd: int | None = None
    loop: str = "auto"           # auto | asyncio | uvloop (uvloop optional)
    http: str = "auto"           # auto | h11 | httptools → maps to hyper only
    ws: str = "auto"
    ws_max_size: int = 16_777_216
    lifespan: str = "auto"       # auto | on | off
    interface: str = "asgi3"
    reload: bool = False
    reload_dirs: list[str] = field(default_factory=list)
    reload_includes: list[str] = field(default_factory=list)
    reload_excludes: list[str] = field(default_factory=list)
    workers: int | None = None
    env_file: str | None = None
    log_config: dict | str | None = None
    log_level: str | None = None
    access_log: bool = True
    use_colors: bool = True
    proxy_headers: bool = False
    forwarded_allow_ips: list[str] | str = "127.0.0.1"
    root_path: str = ""
    limit_concurrency: int | None = None
    limit_max_requests: int | None = None
    timeout_keep_alive: int = 5
    timeout_graceful_shutdown: int | None = None
    ssl_keyfile: str | None = None
    ssl_certfile: str | None = None
    ssl_keyfile_password: str | None = None
    ssl_version: int = ssl.PROTOCOL_TLS_SERVER
    ssl_cert_reqs: int = ssl.CERT_NONE
    ssl_ca_certs: str | None = None
    ssl_ciphers: str = "TLSv1"
    headers: list[tuple[str, str]] = field(default_factory=list)
    factory: bool = False
    h11_max_incomplete_event_size: int | None = None
```

Serialized to JSON/dict and passed to Rust `_rusticorn.Server`.

### 11.2 Environment Variables

Prefix: `RUSTICORN_` (e.g., `RUSTICORN_HOST`, `RUSTICORN_PORT`).

---

## 12. CLI & Python API

### 12.1 CLI

```bash
# Basic
rusticorn main:app
rusticorn main:app --reload --port 8000

# Production
rusticorn main:app --host 0.0.0.0 --port 443 \
  --workers 4 \
  --ssl-keyfile key.pem --ssl-certfile cert.pem \
  --proxy-headers --forwarded-allow-ips='*'

# Unix socket
rusticorn main:app --uds /tmp/rusticorn.sock

# Factory
rusticorn --factory main:create_app
```

### 12.2 Programmatic API

```python
import rusticorn

# Simple
rusticorn.run("main:app", host="0.0.0.0", port=8000, reload=True)

# Advanced
config = rusticorn.Config("main:app", port=8000, workers=4)
server = rusticorn.Server(config)
await server.serve()  # async context
```

### 12.3 App Loading

Support import string patterns:
- `module:app` — attribute access
- `module:app()` — factory with `--factory`
- Direct callable passed to `Config(app=callable)`

Use `importlib` + working directory on `sys.path` (same semantics as uvicorn).

---

## 13. Production Features

### 13.1 Graceful Shutdown

Signal handling (SIGINT, SIGTERM, SIGHUP):

```
Phase 1: SIGTERM received
  → Set shutting_down flag
  → Close listen sockets (stop accepting)
  → Send GOAWAY (HTTP/2) / Connection: close (HTTP/1.1)

Phase 2: Drain (timeout_graceful_shutdown, default 30s)
  → Wait for in-flight requests to complete
  → Cancel remaining after timeout

Phase 3: Lifespan shutdown
  → lifespan.shutdown event
  → Wait for lifespan.shutdown.complete

Phase 4: Exit
  → Second SIGINT → force exit (exit code 1)
```

### 13.2 Health Checks

Built-in endpoints (disabled by default):
```
--health-path /health   → 200 "OK" (bypasses Python app)
--ready-path /ready     → 200 when lifespan complete, 503 during startup
```

### 13.3 Multi-Worker Supervisor

Python-based supervisor (Phase 5):
- Fork/spawn N workers
- Restart crashed workers (optional)
- Shared socket via `SO_REUSEPORT` or pre-bound FD
- Each worker: independent Python interpreter + Tokio runtime

Gunicorn integration (Phase 6):
```python
# gunicorn.conf.py
worker_class = "rusticorn.workers.RusticornWorker"
```

### 13.4 Hot Reload (dev)

File watcher (watchfiles) in Python parent process:
- On change: restart worker subprocess
- Preserve CLI args
- Debounce 250ms

### 13.5 Proxy Headers

When `--proxy-headers`:
- Trust `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host`
- Filter by `--forwarded-allow-ips`
- Update scope `client`, `scheme`, and `headers`

---

## 14. Observability

### 14.1 Logging

- Access log format compatible with uvicorn:
  ```
  INFO:     127.0.0.1:54321 - "GET /api HTTP/1.1" 200 OK
  ```
- Structured JSON option: `--log-format json`
- Rust-side tracing via `tracing` crate; bridge Python logging levels

### 14.2 Metrics (Phase 6)

Prometheus endpoint (`--metrics-port 9090`):
```
rusticorn_requests_total{method="GET",status="200"}
rusticorn_request_duration_seconds_bucket{...}
rusticorn_connections_active
rusticorn_connections_rejected_total
rusticorn_workers{state="running"}
```

### 14.3 OpenTelemetry (Phase 7)

- Trace context propagation (W3C traceparent)
- Span per request: `rusticorn.request`
- Optional export to OTLP

---

## 15. Security

| Concern | Mitigation |
|---------|------------|
| Request smuggling | Hyper's strict parsing; disable ambiguous keep-alive edge cases |
| Slowloris | Read timeouts on headers and body (`timeout_notify`, `timeout_graceful_shutdown`) |
| Large bodies | `--limit-max-requests`, Content-Length validation, chunked limits |
| Header bomb | `--h11-max-incomplete-event-size` equivalent in Hyper config |
| TLS vulnerabilities | rustls with safe defaults; no SSLv3/TLS1.0/1.1 |
| Path traversal (static) | Canonicalize paths, reject `..` |
| Log injection | Sanitize access log fields |

---

## 16. Testing Strategy

### 16.1 Rust Unit Tests

- Scope builder field correctness
- Send/receive state machine transitions
- Header parsing edge cases
- TLS config loading

### 16.2 ASGI Compliance Suite

Port/adapt [asgi-compliance-suite](https://github.com/encode/asgi-compliance) or run equivalent tests:

| Suite | Phase |
|-------|-------|
| HTTP basic request/response | 1 |
| HTTP streaming | 1 |
| HTTP disconnect | 1 |
| Lifespan startup/shutdown | 2 |
| Lifespan failure modes | 2 |
| WebSocket connect/send/receive | 3 |
| WebSocket disconnect | 3 |

### 16.3 Integration Tests

```python
# tests/integration/test_frameworks.py
async def test_fastapi():
    # Start rusticorn with FastAPI app in subprocess
    # Hit /docs, /openapi.json, POST endpoint
    ...

async def test_starlette():
    ...
```

### 16.4 Benchmarks

Compare against uvicorn, hypercorn, granian:
```bash
wrk -t12 -c400 -d30s http://127.0.0.1:8000/echo
```

Test apps:
- Plain echo (minimal Python)
- JSON serialization
- Async DB mock (simulate I/O yield)
- WebSocket fan-out

Target: **≥2× uvicorn throughput** on echo; **≥1.3× on FastAPI JSON** (Phase 6).

---

## 17. Performance Targets

| Metric | Target (Phase 6) |
|--------|------------------|
| Echo RPS (wrk, 12 threads, 400 conn) | > 100k RPS |
| P99 latency (echo, no Python work) | < 5ms |
| Memory per idle connection | < 4 KB |
| Cold start (single worker) | < 500ms |
| Wheel size (manylinux) | < 15 MB |

**Optimization techniques (later phases):**
- `jemalloc` / `mimalloc` global allocator
- LTO + `codegen-units = 1` in release profile
- Pre-built scope dict templates
- Bytes reuse via `BytesMut` pool
- `uvloop` compatibility (optional Python-side loop)

---

## 18. Implementation Phases

### Phase 0 — Foundation (Week 1–2)

**Deliverables:**
- [ ] Cargo workspace + maturin pyproject.toml
- [ ] Empty `_rusticorn` PyO3 module compiling
- [ ] Python package skeleton with CLI stub
- [ ] CI: `cargo test`, `maturin build`, lint (clippy, ruff, mypy)
- [ ] Dev container / nix flake (optional)

**Exit criteria:** `pip install -e .` works; `rusticorn --version` prints version.

---

### Phase 1 — Minimal HTTP/1.1 ASGI (Week 3–6)

**Deliverables:**
- [ ] TCP listener + Hyper HTTP/1.1 server
- [ ] ScopeBuilder for HTTP scope
- [ ] ReceiveChannel + SendChannel Python callables
- [ ] CallbackScheduler with pyo3-async-runtimes
- [ ] Single-worker, single-thread asyncio loop
- [ ] Basic CLI: `rusticorn module:app --port 8000`
- [ ] Echo ASGI app works
- [ ] Starlette TestClient-equivalent manual tests

**Exit criteria:**
- Plain ASGI echo app returns correct response
- Starlette `JSONResponse` works
- ASGI HTTP compliance tests pass (basic subset)

**Key files to implement first:**
1. `rusticorn-core/src/listener.rs`
2. `rusticorn-core/src/protocol/http1.rs`
3. `rusticorn-py/src/bridge/scope.rs`
4. `rusticorn-py/src/bridge/receive.rs`
5. `rusticorn-py/src/bridge/send.rs`
6. `rusticorn-py/src/scheduler.rs`
7. `python/rusticorn/importers.py`

---

### Phase 2 — Lifespan + Production Basics (Week 7–9)

**Deliverables:**
- [ ] Lifespan protocol (startup/shutdown/failed events)
- [ ] Lifespan state propagation to HTTP scope
- [ ] Graceful shutdown (SIGINT/SIGTERM)
- [ ] Access logging
- [ ] `--root-path`, `--proxy-headers`
- [ ] Config serialization Python → Rust
- [ ] `rusticorn.Config` + `rusticorn.Server` API

**Exit criteria:**
- FastAPI app with `@app.on_event("startup")` works
- `state` dict shared correctly
- Clean shutdown with in-flight request drain

---

### Phase 3 — WebSocket (Week 10–12)

**Deliverables:**
- [ ] WebSocket upgrade via Hyper
- [ ] WebSocket scope + events
- [ ] PING/PONG, close handshake
- [ ] `--ws-max-size` enforcement
- [ ] Starlette WebSocketEndpoint tests

**Exit criteria:**
- WebSocket echo works
- FastAPI WebSocket routes work
- ASGI WebSocket compliance tests pass

---

### Phase 4 — HTTP/2 (Week 13–15)

**Deliverables:**
- [ ] Hyper HTTP/2 server
- [ ] ALPN negotiation (with TLS placeholder for cleartext h2c optional)
- [ ] Multiplexed streams → independent ASGI scopes
- [ ] HTTP/2 graceful GOAWAY

**Exit criteria:**
- `curl --http2` works
- Multiple concurrent streams on one connection

---

### Phase 5 — TLS + Multi-Worker (Week 16–19)

**Deliverables:**
- [ ] rustls integration
- [ ] SSL CLI flags matching uvicorn
- [ ] Multi-process worker supervisor
- [ ] `SO_REUSEPORT` / FD passing
- [ ] Certificate reload (SIGHUP)

**Exit criteria:**
- HTTPS FastAPI deployment works
- `--workers 4` scales on multi-core
- Production deployment guide complete

---

### Phase 6 — Production Hardening (Week 20–24)

**Deliverables:**
- [ ] Static file serving (`--static-map`)
- [ ] Pathsend ASGI extension
- [ ] Prometheus metrics
- [ ] Backpressure + connection limits
- [ ] Hot reload (`--reload`)
- [ ] Gunicorn worker class
- [ ] Free-threaded Python 3.13t support
- [ ] manylinux + macOS + Windows wheels

**Exit criteria:**
- Benchmarks meet performance targets
- Full ASGI compliance suite passes
- Documented production deployment on Kubernetes

---

### Phase 7 — Ecosystem & Polish (Week 25+)

**Deliverables:**
- [ ] OpenTelemetry integration
- [ ] uvicorn migration guide
- [ ] Docker official image
- [ ] Homebrew formula
- [ ] Additional ASGI extensions (trace, etc.)

---

## 19. Risk Register

| Risk | Impact | Likelihood | Mitigation |
|------|--------|------------|------------|
| GIL contention under load | High | Medium | Thread pool sizing; free-threaded mode; minimize GIL scope |
| asyncio ↔ Tokio deadlocks | High | Medium | Strict CallbackScheduler; extensive concurrency tests |
| ASGI spec edge cases | Medium | High | Compliance test suite; fuzz send/receive sequences |
| Granian feature parity pressure | Medium | High | Focus on uvicorn compat + ops; don't chase WSGI/RSGI |
| PyO3 version churn | Low | Medium | Pin versions; CI against multiple Python versions |
| HTTP/2 complexity | Medium | Medium | Defer to Phase 4; lean on Hyper's implementation |
| Cross-platform wheel builds | Medium | Medium | cibuildwheel early in Phase 1 CI |

---

## 20. Open Questions

1. **uvloop support:** Require uvloop as optional dep, or stdlib asyncio only in v1?
   - *Recommendation:* Optional; detect and use if installed and `--loop uvloop`.

2. **Supervisor in Rust vs Python:**
   - *Recommendation:* Python supervisor (simpler app reload, matches uvicorn); Rust accepts pre-bound FD.

3. **Monorepo vs single crate:**
   - *Recommendation:* Workspace with `rusticorn-core` (pure Rust) + `rusticorn-py` (PyO3).

4. **MSRV (Minimum Supported Rust Version):**
   - *Recommendation:* Rust 1.78+ (for PyO3 0.23, edition 2021).

5. **Naming:** `_rusticorn` vs `_rusticorn_core` for extension module?
   - *Recommendation:* `_rusticorn` (matches `_granian` pattern).

---

## Appendix A: Minimal ASGI Echo (Reference App)

```python
async def app(scope, receive, send):
    assert scope["type"] == "http"
    await receive()  # consume request body
    await send({
        "type": "http.response.start",
        "status": 200,
        "headers": [(b"content-type", b"text/plain")],
    })
    await send({
        "type": "http.response.body",
        "body": b"Hello, Rusticorn!",
    })
```

---

## Appendix B: Release Profile (Cargo.toml)

```toml
[profile.release]
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
opt-level = 3

[profile.release-with-debug]
inherits = "release"
debug = true
strip = false
```

---

## Appendix C: Key Dependencies

| Crate | Version | Purpose |
|-------|---------|---------|
| tokio | 1.x | Async runtime |
| hyper | 1.x | HTTP/1.1 + HTTP/2 |
| hyper-util | 0.1 | Hyper helpers |
| http | 1.x | HTTP types |
| rustls | 0.23 | TLS |
| tokio-rustls | 0.26 | Async TLS |
| tokio-tungstenite | 0.24 | WebSocket |
| pyo3 | 0.23 | Python bindings |
| pyo3-async-runtimes | 0.23 | Async bridge |
| tracing | 0.1 | Structured logging |
| bytes | 1.x | Zero-copy buffers |
| serde | 1.x | Config (de)serialization |
| anyhow / thiserror | 1.x | Error handling |

---

*Document version: 0.1.0 — 2026-08-03*
*Next review: after Phase 1 exit criteria met*

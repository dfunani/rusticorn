# Rusticorn Tutorial — Build the Same Server From Scratch

This tutorial walks you through **rebuilding Rusticorn step by step**, assuming you know basic programming (variables, functions, loops) but **not** Rust, async networking, or ASGI internals.

Read it in order. Each part builds on the previous one. By the end you will understand:

- What ASGI is and why it matters
- Why we split the project into Rust + Python
- How to glue Rust and Python with PyO3
- How HTTP requests become Python coroutines and back again
- The one bug that makes beginners' servers hang forever (and how we fixed it)

---

## Table of contents

0. [Before you start — concepts explained simply](#part-0-before-you-start--concepts-explained-simply)
1. [Create the empty project](#part-1-create-the-empty-project)
2. [Write the smallest ASGI app in Python](#part-2-write-the-smallest-asgi-app-in-python)
3. [Set up Python packaging + maturin](#part-3-set-up-python-packaging--maturin)
4. [Create the Rust workspace (`rusticorn-core`)](#part-4-create-the-rust-workspace-rusticorn-core)
5. [Build the PyO3 extension skeleton](#part-5-build-the-pyo3-extension-skeleton)
6. [Implement the ASGI bridge (scope, receive, send)](#part-6-implement-the-asgi-bridge-scope-receive-send)
7. [The AsyncioScheduler — the most important piece](#part-7-the-asyncioscheduler--the-most-important-piece)
8. [Handle HTTP requests end-to-end](#part-8-handle-http-requests-end-to-end)
9. [Run the Tokio HTTP server](#part-9-run-the-tokio-http-server)
10. [Add the Python CLI layer](#part-10-add-the-python-cli-layer)
11. [Add WebSocket, lifespan, TLS, HTTP/2](#part-11-add-websocket-lifespan-tls-http2)
12. [Write integration tests](#part-12-write-integration-tests)
13. [Troubleshooting](#part-13-troubleshooting)
14. [What to build next](#part-14-what-to-build-next)

---

## Part 0: Before you start — concepts explained simply

### What is a web server?

When you visit `http://127.0.0.1:8000/hello` in a browser:

1. Your browser opens a **TCP connection** to port 8000 on your machine
2. It sends an **HTTP request** (text like `GET /hello HTTP/1.1`)
3. A **web server** reads that request, decides what to do, and sends back an **HTTP response**
4. The browser shows the response (HTML, JSON, etc.)

Rusticorn is that web server — but instead of returning a fixed HTML page, it calls **your Python code**.

### What is ASGI?

**ASGI** = Asynchronous Server Gateway Interface.

It is a **contract** between a server (Rusticorn) and an app (FastAPI, Starlette, or your own code):

```python
async def app(scope, receive, send):
    ...
```

| Argument | What it is |
|----------|------------|
| `scope` | A dict describing the connection (path, method, headers, …) |
| `receive` | An async function you `await` to get incoming data (request body, WebSocket messages) |
| `send` | An async function you `await` to send outgoing data (response headers/body) |

**Example flow for `GET /`:**

```
Browser → Rusticorn → builds scope dict
                    → calls await app(scope, receive, send)
                    → your app calls await send({"type": "http.response.start", ...})
                    → your app calls await send({"type": "http.response.body", ...})
                    → Rusticorn sends HTTP response to browser
```

FastAPI is just a fancy wrapper that builds this `app` function for you.

### Why Rust + Python?

| Task | Best language | Why |
|------|---------------|-----|
| Business logic, ORMs, FastAPI | Python | Ecosystem, developer speed |
| Accept 10,000 connections, parse HTTP, TLS | Rust | Speed, memory safety, no GIL |

We are **not** rewriting FastAPI in Rust. We are only rewriting the **socket/HTTP layer**.

### Tools you will install

| Tool | Purpose |
|------|---------|
| **Python 3.10+** | Your app + CLI |
| **Rust** (`rustup`) | Native extension |
| **maturin** | Builds Rust code into a Python import (`_rusticorn`) |
| **cargo** | Rust's package manager (comes with Rust) |
| **pytest + httpx** | Test the running server |

Install Rust:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustc --version   # should be 1.78+
```

Install Python tools:

```bash
python3 -m venv .venv
source .venv/bin/activate
pip install maturin httpx pytest click fastapi h2
```

---

## Part 1: Create the empty project

Open a terminal and create a folder:

```bash
mkdir rusticorn && cd rusticorn
git init
```

Create this folder tree (empty files are fine for now):

```
rusticorn/
├── Cargo.toml              ← Rust workspace root
├── pyproject.toml          ← Python package metadata
├── crates/
│   ├── rusticorn-core/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       └── lib.rs
│   └── rusticorn-py/
│       ├── Cargo.toml
│       └── src/
│           └── lib.rs
├── python/
│   └── rusticorn/
│       ├── __init__.py
│       └── __main__.py
└── tests/
    └── integration/
        └── apps/
            └── echo.py
```

**Why two Rust crates?**

- `rusticorn-core` — pure Rust, no Python. Config, TLS, logging. Easy to unit test.
- `rusticorn-py` — depends on `rusticorn-core` + PyO3. Talks to Python.

---

## Part 2: Write the smallest ASGI app in Python

Before building the server, write the app the server will run.

Create `tests/integration/apps/echo.py`:

```python
"""Minimal ASGI app — no FastAPI, no magic."""

async def app(scope, receive, send):
    # 1. We only handle HTTP (not WebSocket or lifespan yet)
    assert scope["type"] == "http"

    # 2. Read the request body (might arrive in multiple chunks)
    body = b""
    while True:
        message = await receive()
        if message["type"] == "http.request":
            body += message.get("body", b"")
            if not message.get("more_body", False):
                break
        elif message["type"] == "http.disconnect":
            return

    # 3. Decide what to send back
    if scope["path"] == "/echo" and body:
        response_body = body
    else:
        response_body = b"Hello, Rusticorn!"

    # 4. Send HTTP response (always two messages: start + body)
    await send({
        "type": "http.response.start",
        "status": 200,
        "headers": [(b"content-type", b"text/plain")],
    })
    await send({
        "type": "http.response.body",
        "body": response_body,
    })
```

**Try to understand this file completely.** Every Rusticorn feature eventually calls something like this.

Test it later with Uvicorn (optional sanity check):

```bash
pip install uvicorn
uvicorn tests.integration.apps.echo:app --port 8000
curl http://127.0.0.1:8000/
```

If that works, your app is correct. The hard part is building a server that calls it.

---

## Part 3: Set up Python packaging + maturin

### `pyproject.toml`

This tells Python "there is a package called rusticorn" and tells maturin "build the Rust extension from this crate":

```toml
[build-system]
requires = ["maturin>=1.7,<2.0"]
build-backend = "maturin"

[project]
name = "rusticorn"
version = "0.1.0"
description = "ASGI web server built in Rust"
requires-python = ">=3.10"
dependencies = ["click>=8.0"]

[project.scripts]
rusticorn = "rusticorn.main:main"

[tool.maturin]
manifest-path = "crates/rusticorn-py/Cargo.toml"
module-name = "_rusticorn"
features = ["pyo3/extension-module"]
```

Key line: `module-name = "_rusticorn"` — Python will `import _rusticorn` to reach Rust code.

### Root `Cargo.toml` (workspace)

```toml
[workspace]
resolver = "2"
members = ["crates/rusticorn-core", "crates/rusticorn-py"]

[workspace.package]
version = "0.1.0"
edition = "2021"

[workspace.dependencies]
tokio = { version = "1", features = ["full"] }
hyper = { version = "1", features = ["server", "http1", "http2"] }
hyper-util = { version = "0.1", features = ["server-auto", "tokio"] }
pyo3 = { version = "0.23", features = ["extension-module"] }
pyo3-async-runtimes = { version = "0.23", features = ["tokio-runtime"] }
rustls = { version = "0.23", default-features = false, features = ["ring", "std"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
# ... (see repo Cargo.toml for full list)
```

### First build

```bash
maturin develop --release
python -c "import _rusticorn; print(_rusticorn.version())"
```

If this prints `0.1.0`, maturin works. The functions inside `_rusticorn` will grow as we implement them.

---

## Part 4: Create the Rust workspace (`rusticorn-core`)

Start with **configuration** — a struct that holds all server settings.

`crates/rusticorn-core/src/config.rs`:

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub host: String,
    pub port: u16,
    pub timeout_keep_alive: u64,
    pub ssl_certfile: Option<std::path::PathBuf>,
    pub ssl_keyfile: Option<std::path::PathBuf>,
    pub http: HttpProtocol,
    // ... more fields as you add features
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum HttpProtocol {
    #[default]
    Auto,
    H1,
    H2,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 8000,
            timeout_keep_alive: 5,
            ssl_certfile: None,
            ssl_keyfile: None,
            http: HttpProtocol::Auto,
        }
    }
}

impl ServerConfig {
    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn is_ssl(&self) -> bool {
        self.ssl_certfile.is_some() && self.ssl_keyfile.is_some()
    }
}
```

**Why JSON?** Python builds a dict, serializes to JSON, Rust deserializes. Simple boundary.

Add other core modules incrementally:

| File | Purpose |
|------|---------|
| `tls.rs` | Load PEM cert/key with rustls, set ALPN for HTTP/2 |
| `proxy.rs` | Parse `X-Forwarded-For`, `X-Forwarded-Proto` |
| `static_files.rs` | Serve files from disk for `--static-map` |
| `access_log.rs` | Log `GET /path 200 1.2ms` |
| `shutdown.rs` | Notify all tasks when SIGINT arrives |

### TLS gotcha (save yourself an hour)

rustls **rejects old X.509 v1 self-signed certs**. When generating test certs:

```bash
openssl req -x509 -newkey rsa:2048 \
  -keyout key.pem -out cert.pem -days 365 -nodes \
  -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost,IP:127.0.0.1"
```

The `-addext` forces X.509 v3 with Subject Alternative Names.

Also call this once before using TLS:

```rust
rustls::crypto::ring::default_provider()
    .install_default()
    .expect("rustls crypto provider");
```

---

## Part 5: Build the PyO3 extension skeleton

`crates/rusticorn-py/src/lib.rs` exposes functions to Python:

```rust
use pyo3::prelude::*;
use pyo3::types::PyDict;
use rusticorn_core::config::ServerConfig;

#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_config(config: &Bound<'_, PyDict>) -> PyResult<ServerConfig> {
    Python::with_gil(|py| {
        let json = py.import("json")?;
        let dumped = json.call_method1("dumps", (config,))?;
        let json_str: String = dumped.extract()?;
        ServerConfig::from_json(&json_str).map_err(|e| {
            pyo3::exceptions::PyValueError::new_err(format!("invalid config: {e}"))
        })
    })
}

#[pyfunction]
fn run_server(py: Python<'_>, app: Py<PyAny>, config: Bound<'_, PyDict>) -> PyResult<()> {
    let server_config = parse_config(&config)?;
    pyo3_async_runtimes::tokio::run(py, async move {
        server::serve(app, server_config)
            .await
            .map_err(|e| pyo3::exceptions::PyRuntimeError::new_err(e.to_string()))
    })
}

#[pymodule]
fn _rusticorn(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(run_server, m)?)?;
    Ok(())
}
```

**What happens when Python calls `run_server(app, config_dict)`:**

1. Rust parses the config dict → `ServerConfig`
2. `pyo3_async_runtimes::tokio::run` starts a **Tokio** runtime on the current thread
3. `server::serve(app, config)` runs until shutdown

---

## Part 6: Implement the ASGI bridge (scope, receive, send)

The bridge converts between Hyper (Rust HTTP library) and ASGI (Python dicts + async callables).

### 6a. Scope — describe the request to Python

`bridge/scope.rs` builds a Python dict matching the ASGI spec:

```rust
pub fn build_http_scope<'py>(
    py: Python<'py>,
    method: &str,
    path: &str,
    headers: &[(Vec<u8>, Vec<u8>)],
    server: SocketAddr,
    client: Option<SocketAddr>,
    // ...
) -> PyResult<Bound<'py, PyDict>> {
    let scope = PyDict::new(py);
    scope.set_item("type", "http")?;
    scope.set_item("http_version", "1.1")?;
    scope.set_item("method", method)?;
    scope.set_item("path", path)?;
    // headers as list of (bytes, bytes) pairs
    // server as (host, port) tuple
    // client as (ip, port) tuple
    Ok(scope)
}
```

FastAPI reads `scope["path"]`, `scope["headers"]`, etc. If your scope dict is wrong, FastAPI breaks in confusing ways.

### 6b. Receive — stream request body to Python

`bridge/receive.rs` creates a Python callable:

```python
# What Python sees (conceptually):
async def receive():
    return {"type": "http.request", "body": b"...", "more_body": False}
```

Rust side:

1. Hyper gives us a byte stream for the request body
2. We push chunks into a channel
3. The Python `receive()` callable waits on that channel

### 6c. Send — collect response from Python

`bridge/send.rs` creates a Python callable that queues ASGI messages:

```python
# What Python sees:
async def send(message):
    # message is {"type": "http.response.start", "status": 200, ...}
    # or {"type": "http.response.body", "body": b"..."}
```

Rust reads from the queue and builds a Hyper `Response`.

---

## Part 7: The AsyncioScheduler — the most important piece

### The problem

Tokio runs connection handlers on **Rust threads**. Your Python app is **async** and needs an **asyncio event loop**.

If you call a Python coroutine from a Tokio thread without a running event loop, **the request hangs forever**. No error. Just hangs.

This is the #1 bug in home-grown PyO3 servers.

### The solution

Run a **dedicated asyncio event loop on its own Python thread**, forever:

```rust
// scheduler.rs (simplified)

pub struct AsyncioScheduler {
    event_loop: Py<PyAny>,
    _thread: JoinHandle<()>,
}

impl AsyncioScheduler {
    pub fn start(py: Python<'_>) -> PyResult<Arc<Self>> {
        let asyncio = py.import("asyncio")?;
        let loop_obj = asyncio.call_method0("new_event_loop")?;
        let event_loop = loop_obj.unbind();

        let thread_loop = event_loop.clone_ref(py);
        let thread = thread::spawn(move || {
            Python::with_gil(|py| {
                let asyncio = py.import("asyncio").unwrap();
                asyncio.call_method1("set_event_loop", (thread_loop.bind(py),)).unwrap();
                thread_loop.bind(py).call_method0("run_forever").unwrap();
            });
        });

        Ok(Arc::new(Self { event_loop, _thread: thread }))
    }

    pub async fn run_coroutine(&self, awaitable: Py<PyAny>) -> PyResult<Py<PyAny>> {
        // Schedule coroutine on the asyncio thread, block until done
        tokio::task::spawn_blocking(move || {
            Python::with_gil(|py| {
                let asyncio = py.import("asyncio")?;
                let fut = asyncio.call_method1(
                    "run_coroutine_threadsafe",
                    (awaitable.bind(py), self.event_loop.bind(py)),
                )?;
                Ok(fut.call_method0("result")?.unbind())
            })
        }).await?
    }
}
```

### How a request uses it

```
1. Tokio accepts TCP connection
2. Hyper parses HTTP request
3. Rust builds scope, receive, send
4. Rust calls: app(scope, receive, send)  → returns a coroutine object
5. scheduler.run_coroutine(that coroutine).await
6. Python app runs on asyncio thread
7. send() queues response messages back to Rust
8. Rust sends HTTP response
```

**Draw this diagram on paper.** If you understand this, you understand Rusticorn.

---

## Part 8: Handle HTTP requests end-to-end

`http_handler.rs` ties everything together:

```rust
pub async fn handle_http_request(
    req: Request<Incoming>,
    state: Arc<ServerState>,
    scheduler: Arc<AsyncioScheduler>,
    loop_ctx: LoopContext,
) -> Result<Response<Full<Bytes>>, hyper::Error> {
    // 1. Optional: health check, static file, proxy headers
    // 2. Build ASGI scope dict
    let scope = build_http_scope(...)?;

    // 3. Create receive/send channels
    let (receive, recv_tx) = create_receive_channel(...);
    let (send, send_rx) = create_send_channel(...);

    // 4. Call Python app
    let app = state.app.clone_ref(py);
    let coro = app.call1((scope, receive, send))?;
    scheduler.run_coroutine(coro).await?;

    // 5. Read response from send channel → build Hyper Response
    let response = build_hyper_response(send_rx)?;
    Ok(response)
}
```

Order matters:

1. Start body streaming task (feeds `recv_tx`)
2. Call app coroutine
3. Collect `http.response.start` and `http.response.body` from send channel

---

## Part 9: Run the Tokio HTTP server

`server.rs` — the main loop:

```rust
pub async fn serve(app: Py<PyAny>, config: ServerConfig) -> anyhow::Result<()> {
    // 1. Start AsyncioScheduler
    let scheduler = AsyncioScheduler::start(py)?;

    // 2. Run lifespan startup (if app supports it)
    run_lifespan(...).await?;

    // 3. Bind TCP listener
    let listener = TcpListener::bind(config.socket_addr()?).await?;

    // 4. Accept loop
    loop {
        let (stream, client_addr) = listener.accept().await?;
        tokio::spawn(async move {
            let service = service_fn(|req| handle_http_request(req, ...));
            if tls {
                // TLS + HTTP/2 via AutoBuilder (ALPN negotiates h2 vs http/1.1)
                serve_connection_with_upgrades(tls_stream, service).await
            } else {
                // Plain HTTP/1.1
                http1::Builder::new().serve_connection(stream, service).await
            }
        });
    }
}
```

### HTTP/2

Browsers only use HTTP/2 over TLS (with few exceptions). When TLS is enabled:

1. rustls ALPN advertises `h2` and `http/1.1`
2. `hyper_util::server::conn::auto::Builder` picks the right protocol
3. Same ASGI bridge — HTTP/2 is transparent to Python

CLI flag: `--http auto|h1|h2`

---

## Part 10: Add the Python CLI layer

Python owns developer-facing ergonomics.

### `config.py` — dataclass mirroring Rust config

```python
@dataclass
class Config:
    app: str
    host: str = "127.0.0.1"
    port: int = 8000
    http: str = "auto"
    ssl_certfile: str | None = None
    ssl_keyfile: str | None = None
    # ...

    def as_dict(self) -> dict[str, Any]:
        return {
            "host": self.host,
            "port": self.port,
            "http": self.http,
            # ...
        }
```

### `server.py` — load app, call Rust

```python
class Server:
    def _run_single(self) -> None:
        from _rusticorn import run_server
        app = self._load_application()   # import "myapp.main:app"
        run_server(app, self.config.as_dict())
```

### `main.py` — click CLI (like uvicorn)

```python
@click.command()
@click.argument("app")
@click.option("--host", default="127.0.0.1")
@click.option("--port", default=8000)
@click.option("--http", default="auto", type=click.Choice(["auto", "h1", "h2"]))
def main(app, host, port, http, ...):
    config = Config(app=app, host=host, port=port, http=http, ...)
    Server(config).run()
```

### `importers.py` — load `myapp.main:app`

Parse `"module.path:object"`, import module, get attribute — same as uvicorn.

### `workers.py` — multi-process and reload

- **Workers:** `fork()` N processes, each runs `_run_single()`
- **Reload:** watch files with `watchfiles`, restart child on change

---

## Part 11: Add WebSocket, lifespan, TLS, HTTP/2

Build these **after** plain HTTP works.

### WebSocket (`websocket.rs`)

1. Detect `Upgrade: websocket` header
2. Build `scope` with `"type": "websocket"`
3. After ASGI handshake messages, bridge Hyper upgrade to `tokio-tungstenite`
4. Map WS frames ↔ ASGI messages (`websocket.receive`, `websocket.send`)

### Lifespan (`lifespan.rs`)

ASGI apps can define startup/shutdown:

```python
async def app(scope, receive, send):
    if scope["type"] == "lifespan":
        while True:
            msg = await receive()
            if msg["type"] == "lifespan.startup":
                await send({"type": "lifespan.startup.complete"})
            ...
```

Run this once at server start, before accepting connections. Track `ready` flag for `--ready-path`.

### TLS (`tls.rs`)

- Load PEM cert + key with `rustls-pemfile`
- Set ALPN protocols based on `--http` flag
- Wrap TCP stream with `tokio-rustls::TlsAcceptor`

### HTTP/2

Already covered in Part 9 — use `AutoBuilder` when TLS is enabled.

### HTTP/3 (not implemented yet)

Would require:

- UDP listener (QUIC, not TCP)
- `quinn` + `h3` crates
- New connection handler parallel to Hyper

Deferred to a future version.

---

## Part 12: Write integration tests

Unit tests can't catch "server hangs" bugs. Test against a **real running server**.

### Shared fixture (`tests/integration/conftest.py`)

```python
def start_rusticorn(app: str, port: int, extra_args=None):
    return subprocess.Popen([
        sys.executable, "-m", "rusticorn", app,
        "--host", "127.0.0.1", "--port", str(port),
        *(extra_args or []),
    ], env={**os.environ, "PYTHONPATH": "python:."})

def _wait_for_server(url, proc, timeout=5.0):
    # Poll httpx.get(url) until success or proc dies
    ...
```

### HTTP/1.1 test

```python
def test_hello(echo_server):
    _, port = echo_server
    r = httpx.get(f"http://127.0.0.1:{port}/")
    assert r.text == "Hello, Rusticorn!"
```

### FastAPI smoke test

```python
def test_fastapi_post_json(fastapi_server):
    _, port = fastapi_server
    r = httpx.post(f"http://127.0.0.1:{port}/items",
                   json={"name": "widget", "price": 9.99})
    assert r.json() == {"name": "widget", "price": 9.99}
```

### HTTP/2 test

```python
def test_http2_over_tls(http2_server):
    proc, port, cert = http2_server
    with httpx.Client(http2=True, verify=str(cert)) as client:
        r = client.get(f"https://127.0.0.1:{port}/")
    assert r.http_version == "HTTP/2"
```

Run all:

```bash
maturin develop --release
PYTHONPATH="python:." pytest tests/integration -v
```

Expected: **10 passed**.

---

## Part 13: Troubleshooting

| Symptom | Likely cause | Fix |
|---------|--------------|-----|
| `ImportError: _rusticorn` | Extension not built | `maturin develop --release` |
| Requests hang forever | No asyncio event loop on worker thread | Implement `AsyncioScheduler` (Part 7) |
| `RuntimeError: TLS config` | Bad cert format | Use X.509 v3 cert with `-addext subjectAltName=...` |
| rustls panic about CryptoProvider | ring provider not installed | Call `default_provider().install_default()` |
| Hyper timer panic | Missing timer on http1 Builder | Add `.timer(TokioTimer::new())` |
| FastAPI 404 on `/docs` | App not loaded correctly | Check import path `module:app` |
| `cargo build` link error | Building without maturin | Use `maturin develop`, not raw `cargo build -p rusticorn-py` |
| Tests can't find `rusticorn` | PYTHONPATH wrong | `PYTHONPATH="python:." pytest ...` |
| HTTP/2 test skipped | Missing `h2` package | `pip install h2` |

### Debug checklist

1. Does the echo app work under uvicorn?
2. Does `import _rusticorn; print(_rusticorn.version())` work?
3. Does `curl http://127.0.0.1:8000/` work with rusticorn in foreground (not background)?
4. Run with `RUST_LOG=debug` or `--log-level debug`
5. Run single test: `pytest tests/integration/test_http.py::test_hello -v -s`

---

## Part 14: What to build next

Suggested order if you're reimplementing for learning:

| Step | Feature | Difficulty |
|------|---------|------------|
| ✅ | HTTP/1.1 + echo app | Medium |
| ✅ | AsyncioScheduler | Hard (conceptually) |
| ✅ | Python CLI | Easy |
| ✅ | Lifespan | Medium |
| ✅ | WebSocket | Hard |
| ✅ | TLS + HTTP/2 | Medium |
| ✅ | Integration tests | Easy |
| 🔜 | HTTP/3 (QUIC) | Very hard |
| 🔜 | OpenTelemetry metrics | Medium |
| 🔜 | PyPI wheels (see [PYPI.md](PYPI.md)) | Medium |

---

## Appendix A: Full file checklist

When you're done, you should have these files (matching the repo):

```
crates/rusticorn-core/src/
  lib.rs, config.rs, tls.rs, proxy.rs, static_files.rs,
  access_log.rs, shutdown.rs

crates/rusticorn-py/src/
  lib.rs, server.rs, http_handler.rs, websocket.rs, lifespan.rs,
  scheduler.rs, runtime.rs, state.rs,
  bridge/mod.rs, bridge/scope.rs, bridge/receive.rs, bridge/send.rs

python/rusticorn/
  __init__.py, __main__.py, main.py, config.py, server.py,
  importers.py, logging.py, workers.py

tests/integration/
  conftest.py, test_http.py, test_fastapi.py, test_http2.py,
  apps/echo.py, apps/fastapi_app.py
```

---

## Appendix B: Glossary

| Term | Meaning |
|------|---------|
| ASGI | Python async web server interface |
| PyO3 | Rust ↔ Python bindings |
| maturin | Tool to ship Rust extensions on PyPI |
| Tokio | Rust async runtime (like asyncio for Rust) |
| Hyper | Rust HTTP library |
| ALPN | TLS extension to pick HTTP/1.1 vs HTTP/2 |
| GIL | Global Interpreter Lock — why we minimize Python in hot paths |
| Scope | ASGI dict describing one connection/request |
| Lifespan | ASGI startup/shutdown hooks |

---

## Appendix C: One-command sanity check

After building everything:

```bash
source .venv/bin/activate
maturin develop --release
pip install fastapi h2 httpx pytest

PYTHONPATH="python:." pytest tests/integration -v
PYTHONPATH="python:." rusticorn tests.integration.apps.echo:app --port 8000 &
sleep 1 && curl http://127.0.0.1:8000/ && kill %1
```

If both succeed: **you rebuilt Rusticorn.** 🎉

For publishing to PyPI, continue to [PYPI.md](PYPI.md).

For architecture deep-dives, see [DESIGN.md](DESIGN.md).

# Rusticorn

A production-grade **ASGI web server for Python**, built in Rust.

Rusticorn targets the same role as [Uvicorn](https://www.uvicorn.org/) and [Hypercorn](https://hypercorn.readthedocs.io/) — with Rust handling network I/O and Python running your ASGI app (FastAPI, Starlette, etc.).

```bash
pip install rusticorn          # after first PyPI publish
# or from source:
maturin develop --release
rusticorn main:app --host 0.0.0.0 --port 8000
```

> **Comparison:** See [docs/COMPARISON.md](docs/COMPARISON.md). Rusticorn is a near drop-in for uvicorn in common deployments — including Gunicorn workers, full `UVICORN_*`/`RUSTICORN_*` env support, WebSocket tuning, and OpenTelemetry tracing.

## Status

**v0.1.0 — Beta** · PyPI-ready (publish via git tag — see [docs/PYPI.md](docs/PYPI.md))

| Feature | Status |
|---------|--------|
| HTTP/1.1 ASGI | ✅ |
| HTTP/2 over TLS (ALPN) | ✅ |
| h2c cleartext HTTP/2 | ✅ (`--http h2`) |
| HTTP/3 over QUIC | ✅ experimental (`--quic-port`) |
| WebSocket ASGI | ✅ |
| Lifespan protocol | ✅ |
| TLS (rustls) | ✅ |
| Multi-worker | ✅ |
| Hot reload | ✅ (`pip install rusticorn[reload]`) |
| Graceful shutdown | ✅ (connection drain) |
| Static files, health/ready | ✅ |
| Prometheus metrics | ✅ (`--metrics-path`) |
| Config files (TOML/JSON/Python) | ✅ (`--config`) |
| UVICORN_* env overrides | ✅ |
| OpenTelemetry export + per-request spans | ✅ optional (`[otel]`) |
| Gunicorn worker class | ✅ (`pip install rusticorn[gunicorn]`) |
| Full UVICORN_* / RUSTICORN_* env vars | ✅ |
| WebSocket tuning (`--ws-*`) | ✅ |
| PyPI wheel packaging | ✅ |

## Quick start

```bash
git clone https://github.com/delalifunani/rusticorn.git
cd rusticorn
python3 -m venv .venv && source .venv/bin/activate
pip install maturin httpx pytest click fastapi h2
maturin develop --release

rusticorn tests.integration.apps.echo:app --port 8000
curl http://127.0.0.1:8000/
```

## HTTP/2 and HTTP/3

```bash
# Generate dev cert (X.509 v3 + SAN required)
openssl req -x509 -newkey rsa:2048 -keyout key.pem -out cert.pem -days 365 -nodes \
  -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1"

# HTTP/2 (TCP + TLS)
rusticorn main:app --ssl-certfile cert.pem --ssl-keyfile key.pem --http auto
curl --http2 -k https://127.0.0.1:8000/

# HTTP/3 (QUIC + TLS) — same port for TCP and UDP
rusticorn main:app --ssl-certfile cert.pem --ssl-keyfile key.pem --quic-port 8000
curl --http3-only -k https://127.0.0.1:8000/
```

## CLI highlights

```bash
rusticorn myapp.main:app \
  --host 0.0.0.0 --port 8000 \
  --workers 4 --reload \
  --http auto \
  --quic-port 8000 \
  --ssl-certfile cert.pem --ssl-keyfile key.pem \
  --proxy-headers --access-log \
  --health-path /health --ready-path /ready \
  --metrics-path /metrics \
  --config rusticorn.toml \
  --app-dir ./src --env-file .env \
  --static-map /static:./public
```

Environment variables (`UVICORN_*` and `RUSTICORN_*`, `RUSTICORN_*` wins):

```bash
export RUSTICORN_HOST=0.0.0.0
export RUSTICORN_PORT=8000
export WEB_CONCURRENCY=4
rusticorn myapp.main:app
```

## Gunicorn

```bash
pip install rusticorn[gunicorn]
gunicorn -k rusticorn.workers.RusticornWorker -w 4 myapp:app
```

## Architecture

```
FastAPI / Starlette / raw ASGI
         │ app(scope, receive, send)
AsyncioScheduler + ASGI bridge (PyO3)
         │
Hyper (HTTP/1.1 + HTTP/2) + Quinn/h3 (HTTP/3)
         │
rusticorn-core (TLS, proxy, static, logging)
```

## Documentation

| Doc | Description |
|-----|-------------|
| [docs/COMPARISON.md](docs/COMPARISON.md) | **Uvicorn vs Hypercorn vs Rusticorn** |
| [docs/TUTORIAL.md](docs/TUTORIAL.md) | Build from scratch (beginner guide) |
| [docs/DESIGN.md](docs/DESIGN.md) | Architecture & roadmap |
| [docs/PYPI.md](docs/PYPI.md) | Publish to PyPI |

## Development

```bash
maturin develop --release
pytest tests/integration -v
cargo test --workspace
maturin build --release   # verify wheel includes python/ + _rusticorn
```

## License

MIT OR Apache-2.0

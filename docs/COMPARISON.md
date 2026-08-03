# Rusticorn vs Uvicorn vs Hypercorn

Feature comparison as of **v0.1.0** — production-ready uvicorn drop-in.

## Summary

| | Uvicorn | Hypercorn | Rusticorn v0.1.0 |
|---|---------|-----------|------------------|
| **Best for** | Default FastAPI server | HTTP/2 + HTTP/3 + TOML config | Rust I/O + uvicorn CLI parity |
| **Drop-in replacement** | — | Partial | **Yes** for common FastAPI/Starlette deployments |
| **PyPI install** | ✅ | ✅ | ✅ (`pip install rusticorn[standard]`) |

Rusticorn matches or exceeds uvicorn on CLI flags, env vars, WebSocket tuning, multi-worker (`SO_REUSEPORT`), Gunicorn worker, TLS reload (SIGHUP), and adds HTTP/2, h2c, HTTP/3, metrics, and OTel.

---

## CLI & configuration parity

| Feature | Uvicorn | Rusticorn |
|---------|---------|-----------|
| `app:module` syntax | ✅ | ✅ |
| `--host` / `--port` / `--uds` / `--fd` | ✅ | ✅ (fd: Unix + Windows) |
| `--workers` / `--reload` | ✅ | ✅ (+ auto `SO_REUSEPORT`) |
| `--http auto/h11/httptools` | ✅ | ✅ (mapped to h1; also supports `h2`) |
| `--ws auto/none/websockets/wsproto` | ✅ | ✅ (`none` passes upgrades to ASGI app) |
| `--ws-*` tuning flags | ✅ | ✅ |
| `UVICORN_*` / `RUSTICORN_*` env | ✅ | ✅ |
| `--config` TOML/JSON/Python | ❌ | ✅ (extension) |
| `--metrics-path` / OTel | ❌ | ✅ (extension) |
| Gunicorn worker | ✅ | ✅ (`RusticornWorker`) |
| `pip install uvicorn[standard]` | ✅ | ✅ (`rusticorn[standard]`) |

---

## Protocol support

| Feature | Uvicorn | Rusticorn |
|---------|---------|-----------|
| HTTP/1.1 | ✅ | ✅ |
| HTTP/2 (TLS) | ❌ | ✅ |
| HTTP/3 (QUIC) | ❌ | ✅ experimental |
| WebSocket | ✅ | ✅ |
| h2c cleartext HTTP/2 | ❌ | ✅ |
| Lifespan / TLS | ✅ | ✅ |
| Static `--static-map` streaming | N/A | ✅ (ETag, 304, Range) |
| ASGI pathsend streaming | ✅ | ✅ |

---

## Intentional differences

1. **ASGI3 only** — `wsgi` / `asgi2` rejected at startup (uvicorn supports legacy interfaces).
2. **`--http h2`** — Rusticorn extension for HTTP/2/h2c; uvicorn has no equivalent.
3. **`ws_per_message_deflate`** — Disabled clients are rejected (400). When enabled, clients connect without compression (same as uvicorn fallback when extension is not negotiated). Full RFC7692 frame compression is implemented in Rust (`ws_deflate`) and will be enabled once validated against all major clients.

---

## Distribution

See [PYPI.md](PYPI.md). CI runs integration tests: HTTP/1.1, HTTP/2, h2c, WebSocket, FastAPI, metrics.

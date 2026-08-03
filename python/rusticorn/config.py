"""Server configuration."""

from __future__ import annotations

import json
import random
import ssl
from dataclasses import asdict, dataclass, field, fields
from pathlib import Path
from typing import Any, Callable


@dataclass
class StaticMap:
    url_prefix: str
    directory: str
    expires: int | None = None


@dataclass
class Config:
    """Rusticorn server configuration (uvicorn-compatible)."""

    app: str | Callable[..., Any]
    host: str = "127.0.0.1"
    port: int = 8000
    uds: str | None = None
    fd: int | None = None
    loop: str = "auto"
    http: str = "auto"
    ws: str = "auto"
    ws_max_size: int = 16_777_216
    ws_max_queue: int = 32
    ws_ping_interval: float | None = 20.0
    ws_ping_timeout: float | None = 20.0
    ws_per_message_deflate: bool = True
    lifespan: str = "auto"
    interface: str = "asgi3"
    reload: bool = False
    reload_dirs: list[str] = field(default_factory=list)
    reload_includes: list[str] = field(default_factory=list)
    reload_excludes: list[str] = field(default_factory=list)
    reload_delay: float = 0.25
    workers: int | None = None
    reuse_port: bool | None = None
    app_dir: str | None = None
    env_file: str | None = None
    log_config: dict[str, Any] | str | None = None
    log_level: str | None = "info"
    access_log: bool = True
    use_colors: bool = True
    server_header: bool = True
    date_header: bool = True
    proxy_headers: bool = False
    forwarded_allow_ips: list[str] | str = "127.0.0.1"
    root_path: str = ""
    limit_concurrency: int | None = None
    limit_max_requests: int | None = None
    limit_max_requests_jitter: int | None = None
    timeout_keep_alive: int = 5
    timeout_graceful_shutdown: int | None = 30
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
    static_maps: list[StaticMap] = field(default_factory=list)
    health_path: str | None = None
    ready_path: str | None = None
    metrics_path: str | None = None
    threads: int | None = None
    py_threads: int = 1
    backlog: int = 2048
    backpressure: int | None = 1024
    blocking_threads: int = 512
    quic_port: int | None = None
    enable_otel: bool = False
    otel_endpoint: str | None = None
    otel_service_name: str | None = None

    def __post_init__(self) -> None:
        if isinstance(self.forwarded_allow_ips, str):
            if self.forwarded_allow_ips == "*":
                self.forwarded_allow_ips = ["*"]
            else:
                self.forwarded_allow_ips = [
                    ip.strip() for ip in self.forwarded_allow_ips.split(",")
                ]

    def apply_request_jitter(self) -> None:
        """Randomize limit_max_requests per worker (uvicorn-compatible)."""
        if self.limit_max_requests is not None and self.limit_max_requests_jitter:
            jitter = random.randint(0, self.limit_max_requests_jitter)
            self.limit_max_requests = max(1, self.limit_max_requests + jitter)

    def effective_reuse_port(self) -> bool:
        """Enable SO_REUSEPORT when explicitly set or for multi-worker TCP binds."""
        if self.reuse_port is not None:
            return self.reuse_port
        workers = self.workers or 1
        return workers > 1 and self.fd is None and not self.uds

    def as_dict(self) -> dict[str, Any]:
        """Serialize config for the Rust extension."""
        from rusticorn.compat import normalize_http, normalize_ws

        data: dict[str, Any] = {
            "host": self.host,
            "port": self.port,
            "workers": self.workers or 1,
            "reuse_port": self.effective_reuse_port(),
            "py_threads": self.py_threads,
            "backlog": self.backlog,
            "backpressure": self.backpressure,
            "blocking_threads": self.blocking_threads,
            "root_path": self.root_path,
            "proxy_headers": self.proxy_headers,
            "forwarded_allow_ips": self.forwarded_allow_ips,
            "access_log": self.access_log,
            "log_level": self.log_level or "info",
            "timeout_keep_alive": self.timeout_keep_alive,
            "timeout_graceful_shutdown": self.timeout_graceful_shutdown,
            "limit_concurrency": self.limit_concurrency,
            "limit_max_requests": self.limit_max_requests,
            "ssl_ciphers": self.ssl_ciphers,
            "lifespan": self.lifespan,
            "http": normalize_http(self.http),
            "ws": normalize_ws(self.ws),
            "ws_max_size": self.ws_max_size,
            "ws_max_queue": self.ws_max_queue,
            "ws_ping_interval": self.ws_ping_interval,
            "ws_ping_timeout": self.ws_ping_timeout,
            "ws_per_message_deflate": self.ws_per_message_deflate,
            "server_header": self.server_header,
            "date_header": self.date_header,
            "extra_headers": list(self.headers),
            "static_maps": [
                {
                    "url_prefix": m.url_prefix,
                    "directory": str(Path(m.directory).resolve()),
                    "expires": m.expires,
                }
                for m in self.static_maps
            ],
        }

        if self.uds:
            data["uds"] = self.uds
        if self.fd is not None:
            data["fd"] = self.fd
        if self.threads is not None:
            data["threads"] = self.threads
        if self.ssl_certfile:
            data["ssl_certfile"] = self.ssl_certfile
        if self.ssl_keyfile:
            data["ssl_keyfile"] = self.ssl_keyfile
        if self.ssl_keyfile_password:
            data["ssl_keyfile_password"] = self.ssl_keyfile_password
        if self.ssl_ca_certs:
            data["ssl_ca_certs"] = self.ssl_ca_certs
        if self.health_path:
            data["health_path"] = self.health_path
        if self.ready_path:
            data["ready_path"] = self.ready_path
        if self.metrics_path:
            data["metrics_path"] = self.metrics_path
        if self.h11_max_incomplete_event_size is not None:
            data["h11_max_incomplete_size"] = self.h11_max_incomplete_event_size
        if self.quic_port is not None:
            data["quic_port"] = self.quic_port

        return data

    def to_worker_payload(self) -> str:
        """Serialize config for child worker processes."""
        if not isinstance(self.app, str):
            msg = "Multi-worker mode requires an app import string (e.g. main:app)"
            raise RuntimeError(msg)
        payload: dict[str, Any] = {
            "app": self.app,
            "factory": self.factory,
            "loop": self.loop,
        }
        for f in fields(self):
            if f.name in {"app", "factory", "reload", "workers"}:
                continue
            payload[f.name] = getattr(self, f.name)
        payload["reload"] = False
        payload["workers"] = 1
        return json.dumps(payload, default=str)

    @classmethod
    def from_worker_payload(cls, payload: str) -> Config:
        """Restore config in a worker process."""
        data = json.loads(payload)
        app = data.pop("app")
        factory = data.pop("factory", False)
        headers = data.get("headers", [])
        if headers and isinstance(headers[0], list):
            data["headers"] = [tuple(h) for h in headers]
        static_maps = data.get("static_maps", [])
        if static_maps and isinstance(static_maps[0], dict):
            data["static_maps"] = [StaticMap(**m) for m in static_maps]
        field_names = {f.name for f in fields(cls)}
        kwargs = {k: v for k, v in data.items() if k in field_names}
        return cls(app=app, factory=factory, **kwargs)

    def as_json(self) -> str:
        return json.dumps(self.as_dict())

    def merge_cli_overrides(self, overrides: dict[str, Any]) -> None:
        """Apply non-None CLI values on top of file-based config."""
        for key, value in overrides.items():
            if value is None:
                continue
            if key == "headers" and value:
                self.headers = value
            elif key == "static_maps" and value:
                self.static_maps = value
            elif hasattr(self, key):
                setattr(self, key, value)

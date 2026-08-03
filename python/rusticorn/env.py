"""Environment variable overrides (uvicorn-compatible + RUSTICORN_*)."""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from rusticorn.config import Config

# Maps env suffix -> Config field name (UVICORN_* and RUSTICORN_*).
_ENV_MAP: dict[str, str] = {
    "APP": "app",
    "HOST": "host",
    "PORT": "port",
    "UDS": "uds",
    "FD": "fd",
    "LOOP": "loop",
    "HTTP": "http",
    "WS": "ws",
    "WS_MAX_SIZE": "ws_max_size",
    "WS_MAX_QUEUE": "ws_max_queue",
    "WS_PING_INTERVAL": "ws_ping_interval",
    "WS_PING_TIMEOUT": "ws_ping_timeout",
    "WS_PER_MESSAGE_DEFLATE": "ws_per_message_deflate",
    "LIFESPAN": "lifespan",
    "INTERFACE": "interface",
    "REUSE_PORT": "reuse_port",
    "RELOAD": "reload",
    "RELOAD_DELAY": "reload_delay",
    "LOG_CONFIG": "log_config",
    "LOG_LEVEL": "log_level",
    "ACCESS_LOG": "access_log",
    "USE_COLORS": "use_colors",
    "PROXY_HEADERS": "proxy_headers",
    "SERVER_HEADER": "server_header",
    "DATE_HEADER": "date_header",
    "FORWARDED_ALLOW_IPS": "forwarded_allow_ips",
    "ROOT_PATH": "root_path",
    "LIMIT_CONCURRENCY": "limit_concurrency",
    "BACKLOG": "backlog",
    "LIMIT_MAX_REQUESTS": "limit_max_requests",
    "LIMIT_MAX_REQUESTS_JITTER": "limit_max_requests_jitter",
    "TIMEOUT_KEEP_ALIVE": "timeout_keep_alive",
    "TIMEOUT_GRACEFUL_SHUTDOWN": "timeout_graceful_shutdown",
    "SSL_KEYFILE": "ssl_keyfile",
    "SSL_CERTFILE": "ssl_certfile",
    "SSL_KEYFILE_PASSWORD": "ssl_keyfile_password",
    "SSL_VERSION": "ssl_version",
    "SSL_CERT_REQS": "ssl_cert_reqs",
    "SSL_CA_CERTS": "ssl_ca_certs",
    "SSL_CIPHERS": "ssl_ciphers",
    "APP_DIR": "app_dir",
    "ENV_FILE": "env_file",
    "BACKPRESSURE": "backpressure",
    "H11_MAX_INCOMPLETE_EVENT_SIZE": "h11_max_incomplete_event_size",
    "QUIC_PORT": "quic_port",
    "METRICS_PATH": "metrics_path",
    "HEALTH_PATH": "health_path",
    "READY_PATH": "ready_path",
    "FACTORY": "factory",
    "ENABLE_OTEL": "enable_otel",
    "OTEL_ENDPOINT": "otel_endpoint",
    "OTEL_SERVICE_NAME": "otel_service_name",
}

_BOOL_FIELDS = {
    "reload",
    "proxy_headers",
    "factory",
    "access_log",
    "use_colors",
    "server_header",
    "date_header",
    "ws_per_message_deflate",
    "enable_otel",
    "reuse_port",
}

_INT_FIELDS = {
    "port",
    "fd",
    "workers",
    "backlog",
    "ws_max_size",
    "ws_max_queue",
    "h11_max_incomplete_event_size",
    "timeout_keep_alive",
    "timeout_graceful_shutdown",
    "limit_concurrency",
    "limit_max_requests",
    "limit_max_requests_jitter",
    "quic_port",
    "backpressure",
    "ssl_version",
    "ssl_cert_reqs",
}

_FLOAT_FIELDS = {"reload_delay", "ws_ping_interval", "ws_ping_timeout"}


def _coerce(field: str, value: str) -> Any:
    if field in _BOOL_FIELDS:
        return value.lower() in {"1", "true", "yes", "on"}
    if field in _INT_FIELDS:
        return int(value)
    if field in _FLOAT_FIELDS:
        return float(value)
    if field == "log_config" and value.endswith(".json"):
        return value
    if field == "app" and not hasattr(value, "__call__"):
        return value
    return value


def _env_value(prefix: str, suffix: str) -> str | None:
    key = f"{prefix}_{suffix}"
    return os.environ.get(key)


def _apply_mapped(config: Config, prefix: str) -> None:
    for suffix, field in _ENV_MAP.items():
        value = _env_value(prefix, suffix)
        if value is None:
            continue
        if field == "app" and not isinstance(config.app, str):
            continue
        setattr(config, field, _coerce(field, value))


def _apply_list_env(config: Config, prefix: str, suffix: str, field: str) -> None:
    key = f"{prefix}_{suffix}"
    if key not in os.environ:
        return
    raw = os.environ[key]
    items = [item.strip() for item in raw.split(",") if item.strip()]
    if items:
        setattr(config, field, items)


def apply_env_overrides(config: Config) -> Config:
    """Apply RUSTICORN_*, UVICORN_*, and WEB_CONCURRENCY environment variables."""
    # RUSTICORN_* takes precedence over UVICORN_* for the same setting.
    _apply_mapped(config, "UVICORN")
    _apply_mapped(config, "RUSTICORN")

    for suffix, field in (
        ("RELOAD_DIR", "reload_dirs"),
        ("RELOAD_INCLUDE", "reload_includes"),
        ("RELOAD_EXCLUDE", "reload_excludes"),
    ):
        _apply_list_env(config, "RUSTICORN", suffix, field)
        _apply_list_env(config, "UVICORN", suffix, field)

    if "FORWARDED_ALLOW_IPS" in os.environ:
        config.forwarded_allow_ips = os.environ["FORWARDED_ALLOW_IPS"]

    if "WEB_CONCURRENCY" in os.environ and config.workers is None:
        config.workers = int(os.environ["WEB_CONCURRENCY"])

    for prefix in ("RUSTICORN", "UVICORN"):
        key = f"{prefix}_HEADER"
        raw = os.environ.get(key)
        if raw and ":" in raw:
            name, value = raw.split(":", 1)
            config.headers.append((name.strip(), value.strip()))

    if isinstance(config.log_config, str) and config.log_config.endswith(".json"):
        path = config.log_config
        try:
            config.log_config = json.loads(Path(path).read_text(encoding="utf-8"))
        except OSError:
            pass

    return config

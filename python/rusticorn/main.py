"""Rusticorn CLI entry point."""

from __future__ import annotations

import click

from rusticorn import __version__, rust_version
from rusticorn.config import Config, StaticMap
from rusticorn.config_loader import config_from_file
from rusticorn.env import apply_env_overrides
from rusticorn.server import Server


def _parse_headers(headers: tuple[str, ...]) -> list[tuple[str, str]]:
    parsed: list[tuple[str, str]] = []
    for h in headers:
        if ":" not in h:
            raise click.BadParameter(f"Invalid header format: {h!r}. Use NAME:VALUE")
        name, value = h.split(":", 1)
        parsed.append((name.strip(), value.strip()))
    return parsed


def _parse_static_maps(static_maps: tuple[str, ...]) -> list[StaticMap]:
    parsed: list[StaticMap] = []
    for sm in static_maps:
        if ":" not in sm:
            raise click.BadParameter(f"Invalid static-map format: {sm!r}. Use URL_PREFIX:DIR")
        prefix, directory = sm.split(":", 1)
        parsed.append(StaticMap(url_prefix=prefix, directory=directory))
    return parsed


@click.command(context_settings={"help_option_names": ["-h", "--help"]})
@click.argument("app", required=False)
@click.option("--config", "config_file", default=None, help="TOML/JSON/Python config file.")
@click.option("--host", default=None, help="Bind socket to this host.")
@click.option("--port", default=None, type=int, help="Bind socket to this port.")
@click.option("--uds", default=None, help="Bind to a UNIX domain socket.")
@click.option("--fd", default=None, type=int, help="Bind to socket from this file descriptor.")
@click.option("--app-dir", default=None, help="Look for APP in the specified directory.")
@click.option("--env-file", default=None, help="Environment file (.env).")
@click.option("--reload", is_flag=True, default=None, help="Enable auto-reload.")
@click.option("--reload-dir", "reload_dirs", multiple=True, help="Directories to watch for reload.")
@click.option("--reload-include", "reload_includes", multiple=True, help="Glob patterns to include.")
@click.option("--reload-exclude", "reload_excludes", multiple=True, help="Glob patterns to exclude.")
@click.option("--reload-delay", default=None, type=float, help="Delay before reload (seconds).")
@click.option("--workers", default=None, type=int, help="Number of worker processes.")
@click.option(
    "--reuse-port/--no-reuse-port",
    default=None,
    help="SO_REUSEPORT for multi-worker binding (auto-enabled when workers > 1).",
)
@click.option("--loop", "loop_impl", default=None, help="Event loop implementation.")
@click.option(
    "--lifespan",
    default=None,
    type=click.Choice(["auto", "on", "off"]),
    help="Lifespan protocol mode.",
)
@click.option(
    "--http",
    default=None,
    type=click.Choice(["auto", "h1", "h2", "h11", "httptools"]),
    help="HTTP mode (h11/httptools=HTTP/1.1; h2=HTTP/2; auto=ALPN negotiate).",
)
@click.option(
    "--ws",
    default=None,
    type=click.Choice(["auto", "none", "websockets", "wsproto", "websockets-sansio"]),
    help="WebSocket mode (none passes upgrades to the ASGI app).",
)
@click.option("--ws-max-size", default=None, type=int, help="WebSocket max message size.")
@click.option("--ws-max-queue", default=None, type=int, help="WebSocket max message queue.")
@click.option("--ws-ping-interval", default=None, type=float, help="WebSocket ping interval.")
@click.option("--ws-ping-timeout", default=None, type=float, help="WebSocket ping timeout.")
@click.option(
    "--ws-per-message-deflate/--no-ws-per-message-deflate",
    default=None,
    help="WebSocket per-message deflate.",
)
@click.option("--proxy-headers/--no-proxy-headers", default=None, help="Trust X-Forwarded-* headers.")
@click.option("--forwarded-allow-ips", default=None, help="IPs allowed to set proxy headers.")
@click.option("--root-path", default=None, help="Root path for sub-mounted applications.")
@click.option("--limit-concurrency", default=None, type=int, help="Max concurrent connections.")
@click.option("--limit-max-requests", default=None, type=int, help="Max requests before shutdown.")
@click.option(
    "--limit-max-requests-jitter",
    default=None,
    type=int,
    help="Random jitter added to limit-max-requests per worker.",
)
@click.option("--timeout-keep-alive", default=None, type=int, help="Keep-alive timeout in seconds.")
@click.option(
    "--timeout-graceful-shutdown",
    default=None,
    type=int,
    help="Graceful shutdown timeout in seconds.",
)
@click.option("--ssl-keyfile", default=None, help="SSL key file.")
@click.option("--ssl-certfile", default=None, help="SSL certificate file.")
@click.option("--ssl-ca-certs", default=None, help="CA certificates for mTLS.")
@click.option("--ssl-keyfile-password", default=None, help="SSL key file password.")
@click.option("--ssl-version", default=None, type=int, help="SSL version (stdlib constant).")
@click.option("--ssl-cert-reqs", default=None, type=int, help="SSL cert requirements.")
@click.option("--ssl-ciphers", default=None, help="SSL cipher suite.")
@click.option("--access-log/--no-access-log", default=None, help="Enable access log.")
@click.option("--use-colors/--no-use-colors", default=None, help="Enable colored logs.")
@click.option("--server-header/--no-server-header", default=None, help="Send Server response header.")
@click.option("--date-header/--no-date-header", default=None, help="Send Date response header.")
@click.option(
    "--log-level",
    default=None,
    type=click.Choice(["critical", "error", "warning", "info", "debug", "trace"]),
    help="Log level.",
)
@click.option("--log-config", default=None, help="Logging config JSON file (uvicorn-style).")
@click.option("--factory", is_flag=True, default=None, help="Load application from factory.")
@click.option("--header", "headers", multiple=True, help="Extra response header (NAME:VALUE).")
@click.option("--static-map", "static_maps", multiple=True, help="Static mount (URL_PREFIX:DIR).")
@click.option("--health-path", default=None, help="Built-in health check path.")
@click.option("--ready-path", default=None, help="Built-in readiness check path.")
@click.option("--metrics-path", default=None, help="Prometheus metrics endpoint path.")
@click.option("--quic-port", default=None, type=int, help="UDP port for HTTP/3 (QUIC).")
@click.option("--backlog", default=None, type=int, help="Socket listen backlog.")
@click.option(
    "--interface",
    default=None,
    type=click.Choice(["auto", "asgi3", "asgi2", "wsgi"]),
    help="Application interface (asgi3 default).",
)
@click.option(
    "--h11-max-incomplete-event-size",
    default=None,
    type=int,
    help="HTTP/1.1 max incomplete event size.",
)
@click.option("--enable-otel", is_flag=True, default=None, help="Enable OpenTelemetry export.")
@click.option("--otel-endpoint", default=None, help="OTLP endpoint (default localhost:4317).")
@click.option("--otel-service-name", default=None, help="OTEL service.name resource.")
@click.version_option(__version__, prog_name="rusticorn")
def main(
    app: str | None,
    config_file: str | None,
    host: str | None,
    port: int | None,
    uds: str | None,
    fd: int | None,
    app_dir: str | None,
    env_file: str | None,
    reload: bool | None,
    reload_dirs: tuple[str, ...],
    reload_includes: tuple[str, ...],
    reload_excludes: tuple[str, ...],
    reload_delay: float | None,
    workers: int | None,
    reuse_port: bool | None,
    loop_impl: str | None,
    lifespan: str | None,
    http: str | None,
    ws: str | None,
    ws_max_size: int | None,
    ws_max_queue: int | None,
    ws_ping_interval: float | None,
    ws_ping_timeout: float | None,
    ws_per_message_deflate: bool | None,
    proxy_headers: bool | None,
    forwarded_allow_ips: str | None,
    root_path: str | None,
    limit_concurrency: int | None,
    limit_max_requests: int | None,
    limit_max_requests_jitter: int | None,
    timeout_keep_alive: int | None,
    timeout_graceful_shutdown: int | None,
    ssl_keyfile: str | None,
    ssl_certfile: str | None,
    ssl_ca_certs: str | None,
    ssl_keyfile_password: str | None,
    ssl_version: int | None,
    ssl_cert_reqs: int | None,
    ssl_ciphers: str | None,
    access_log: bool | None,
    use_colors: bool | None,
    server_header: bool | None,
    date_header: bool | None,
    log_level: str | None,
    log_config: str | None,
    factory: bool | None,
    headers: tuple[str, ...],
    static_maps: tuple[str, ...],
    health_path: str | None,
    ready_path: str | None,
    metrics_path: str | None,
    quic_port: int | None,
    backlog: int | None,
    interface: str | None,
    h11_max_incomplete_event_size: int | None,
    enable_otel: bool | None,
    otel_endpoint: str | None,
    otel_service_name: str | None,
) -> None:
    """Run an ASGI application with Rusticorn."""
    if app is None and config_file is None:
        rv = rust_version()
        if rv:
            click.echo(f"rusticorn {__version__} (rust core {rv})")
        else:
            click.echo(f"rusticorn {__version__} (rust core not built)")
        click.echo(click.get_current_context().get_help())
        raise SystemExit(0)

    if config_file:
        config = config_from_file(config_file, app=app)
    else:
        config = Config(app=app)  # type: ignore[arg-type]

    parsed_headers = _parse_headers(headers) if headers else None
    parsed_static = _parse_static_maps(static_maps) if static_maps else None

    config.merge_cli_overrides(
        {
            "host": host,
            "port": port,
            "uds": uds,
            "fd": fd,
            "app_dir": app_dir,
            "env_file": env_file,
            "reload": reload,
            "reload_dirs": list(reload_dirs) if reload_dirs else None,
            "reload_includes": list(reload_includes) if reload_includes else None,
            "reload_excludes": list(reload_excludes) if reload_excludes else None,
            "reload_delay": reload_delay,
            "workers": workers,
            "reuse_port": reuse_port,
            "loop": loop_impl,
            "lifespan": lifespan,
            "http": http,
            "ws": ws,
            "ws_max_size": ws_max_size,
            "ws_max_queue": ws_max_queue,
            "ws_ping_interval": ws_ping_interval,
            "ws_ping_timeout": ws_ping_timeout,
            "ws_per_message_deflate": ws_per_message_deflate,
            "proxy_headers": proxy_headers,
            "forwarded_allow_ips": forwarded_allow_ips,
            "root_path": root_path,
            "limit_concurrency": limit_concurrency,
            "limit_max_requests": limit_max_requests,
            "limit_max_requests_jitter": limit_max_requests_jitter,
            "timeout_keep_alive": timeout_keep_alive,
            "timeout_graceful_shutdown": timeout_graceful_shutdown,
            "ssl_keyfile": ssl_keyfile,
            "ssl_certfile": ssl_certfile,
            "ssl_ca_certs": ssl_ca_certs,
            "ssl_keyfile_password": ssl_keyfile_password,
            "ssl_version": ssl_version,
            "ssl_cert_reqs": ssl_cert_reqs,
            "ssl_ciphers": ssl_ciphers,
            "access_log": access_log,
            "use_colors": use_colors,
            "server_header": server_header,
            "date_header": date_header,
            "log_level": log_level,
            "log_config": log_config,
            "factory": factory,
            "headers": parsed_headers,
            "static_maps": parsed_static,
            "health_path": health_path,
            "ready_path": ready_path,
            "metrics_path": metrics_path,
            "quic_port": quic_port,
            "backlog": backlog,
            "interface": interface,
            "h11_max_incomplete_event_size": h11_max_incomplete_event_size,
            "enable_otel": enable_otel,
            "otel_endpoint": otel_endpoint,
            "otel_service_name": otel_service_name,
        }
    )

    apply_env_overrides(config)
    config.apply_request_jitter()
    Server(config).run()


if __name__ == "__main__":
    main()

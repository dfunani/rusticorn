"""Multi-process worker supervisor, hot reload, and Gunicorn integration."""

from __future__ import annotations

import asyncio
import logging
import multiprocessing
import os
import signal
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from rusticorn.config import Config
    from rusticorn.server import Server


def run_multiprocess(server: Server) -> None:
    """Spawn multiple worker processes with basic restart on crash."""
    workers = server.config.workers or 1
    payload = server.config.to_worker_payload()
    processes: list[multiprocessing.Process] = []

    def handle_sigterm(signum: int, frame: object) -> None:
        for p in processes:
            if p.is_alive():
                p.terminate()

    signal.signal(signal.SIGTERM, handle_sigterm)
    signal.signal(signal.SIGINT, handle_sigterm)

    for _ in range(workers):
        p = multiprocessing.Process(target=_worker_entry, args=(payload,))
        p.start()
        processes.append(p)

    while processes:
        for p in list(processes):
            p.join(timeout=0.5)
            if not p.is_alive():
                processes.remove(p)
                if p.exitcode not in (0, None):
                    replacement = multiprocessing.Process(target=_worker_entry, args=(payload,))
                    replacement.start()
                    processes.append(replacement)


def _worker_entry(payload: str) -> None:
    """Worker process entry point."""
    from rusticorn.config import Config
    from rusticorn.server import Server

    config = Config.from_worker_payload(payload)
    config.apply_request_jitter()
    Server(config)._run_single()


def run_with_reload(server: Server) -> None:
    """Run server with auto-reload on file changes."""
    try:
        from watchfiles import run_process
    except ImportError as exc:
        msg = "Install reload extras: pip install rusticorn[reload]"
        raise RuntimeError(msg) from exc

    import fnmatch

    watch_dirs = server.config.reload_dirs or [os.getcwd()]
    includes = server.config.reload_includes or ["*.py"]
    excludes = set(server.config.reload_excludes or [])

    def watch_filter(change: object, path: str) -> bool:
        if excludes and any(fnmatch.fnmatch(path, pat) for pat in excludes):
            return False
        return any(fnmatch.fnmatch(path, pat) for pat in includes)

    def target() -> None:
        server._run_single()

    run_process(
        *watch_dirs,
        target=target,
        watch_filter=watch_filter,
    )


def _gunicorn_config_to_rusticorn(worker: Any) -> Config:
    """Map a Gunicorn worker instance to a Rusticorn Config."""
    from rusticorn.config import Config

    cfg = worker.cfg
    config = Config(app=worker.wsgi)

    if cfg.bind:
        host, port_str = cfg.bind[0].rsplit(":", 1)
        config.host = host.strip("[]")
        config.port = int(port_str)

    config.workers = 1
    config.backlog = cfg.backlog
    config.timeout_keep_alive = int(cfg.keepalive or config.timeout_keep_alive)
    if cfg.graceful_timeout:
        config.timeout_graceful_shutdown = int(cfg.graceful_timeout)
    if cfg.max_requests:
        config.limit_max_requests = int(cfg.max_requests)
    config.access_log = cfg.accesslog is not None
    config.log_level = cfg.loglevel.lower() if cfg.loglevel else config.log_level
    config.proxy_headers = True
    config.forwarded_allow_ips = "*"

    if cfg.certfile:
        config.ssl_certfile = cfg.certfile
    if cfg.keyfile:
        config.ssl_keyfile = cfg.keyfile
    if cfg.ca_certs:
        config.ssl_ca_certs = cfg.ca_certs
    if cfg.ssl_version:
        config.ssl_version = cfg.ssl_version
    if cfg.cert_reqs is not None:
        config.ssl_cert_reqs = cfg.cert_reqs
    if cfg.ciphers:
        config.ssl_ciphers = cfg.ciphers

    return config


try:
    from gunicorn.workers.base import Worker

    class RusticornWorker(Worker):
        """Gunicorn worker that serves an ASGI app via Rusticorn."""

        CONFIG_KWARGS = {"loop": "auto", "http": "auto", "lifespan": "auto"}

        def __init__(self, *args: Any, **kwargs: Any) -> None:
            super().__init__(*args, **kwargs)
            self.config: Config | None = None

        def init_process(self) -> None:
            self.config = _gunicorn_config_to_rusticorn(self)
            self._redirect_logs()
            if self.cfg.loop in {"uvloop", "auto"}:
                try:
                    import uvloop

                    uvloop.install()
                except ImportError:
                    pass
            super().init_process()

        def _redirect_logs(self) -> None:
            logger = logging.getLogger("rusticorn")
            logger.handlers = self.log.handlers
            logger.setLevel(self.log.loglevel)
            logger.propagate = False

        async def _serve(self) -> None:
            from rusticorn.server import Server

            assert self.config is not None
            self.config.app = self.wsgi
            sockets = [sock.fileno() for sock in self.sockets]
            server = Server(self.config)
            await server.serve(sockets=sockets)

        def run(self) -> None:
            asyncio.run(self._serve())

except ImportError:
    RusticornWorker = None  # type: ignore[misc, assignment]

"""Rusticorn — a production-grade ASGI web server for Python, built in Rust."""

from __future__ import annotations

from rusticorn.config import Config
from rusticorn.server import Server

__version__ = "0.1.0"

try:
    from rusticorn._rusticorn import version as _rust_version
except ImportError:  # pragma: no cover
    _rust_version = None  # type: ignore[assignment]


def rust_version() -> str | None:
    """Return the compiled Rust extension version, or None if not built."""
    if _rust_version is None:
        return None
    return _rust_version()


def run(
    app: str | Config,
    *,
    host: str = "127.0.0.1",
    port: int = 8000,
    **kwargs: object,
) -> None:
    """Run an ASGI application (uvicorn-compatible entry point)."""
    if isinstance(app, str):
        config = Config(app, host=host, port=port, **kwargs)  # type: ignore[arg-type]
    else:
        config = app
    Server(config).run()


__all__ = ["Config", "Server", "__version__", "run", "rust_version"]

try:
    from rusticorn.workers import RusticornWorker
except ImportError:
    RusticornWorker = None  # type: ignore[misc, assignment]

if RusticornWorker is not None:
    __all__.append("RusticornWorker")

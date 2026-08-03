"""Server lifecycle management."""

from __future__ import annotations

from typing import TYPE_CHECKING

from rusticorn.importers import ensure_import_path, load_app, load_env_file
from rusticorn.logging import setup_logging

if TYPE_CHECKING:
    from rusticorn.config import Config


class Server:
    """Rusticorn ASGI server."""

    def __init__(self, config: Config) -> None:
        self.config = config
        self._loaded_app = None

    def _load_application(self) -> object:
        if self._loaded_app is not None:
            return self._loaded_app

        load_env_file(self.config.env_file)
        ensure_import_path(app_dir=self.config.app_dir)
        if isinstance(self.config.app, str):
            app = load_app(self.config.app, factory=self.config.factory)
        else:
            app = self.config.app

        if self.config.enable_otel:
            from rusticorn.otel import wrap_app_with_tracing

            app = wrap_app_with_tracing(app)

        self._loaded_app = app
        return app

    def _validate_interface(self) -> None:
        iface = self.config.interface.lower()
        if iface in {"wsgi", "asgi2", "asgi2.0"}:
            msg = (
                f"interface {self.config.interface!r} is not supported; "
                "rusticorn only supports ASGI3 applications"
            )
            raise RuntimeError(msg)

    def run(self, sockets: list[int] | None = None) -> None:
        """Run the server (blocking)."""
        self._validate_interface()
        load_env_file(self.config.env_file)
        setup_logging(
            log_level=self.config.log_level or "info",
            access_log=self.config.access_log,
            log_config=self.config.log_config,
            use_colors=self.config.use_colors,
        )

        if self.config.enable_otel:
            from rusticorn.otel import setup_otel

            setup_otel(self.config)

        workers = self.config.workers or 1
        if workers > 1:
            from rusticorn.workers import run_multiprocess

            run_multiprocess(self)
            return

        if self.config.reload:
            from rusticorn.workers import run_with_reload

            run_with_reload(self)
            return

        self._run_single(sockets=sockets)

    def _run_single(self, sockets: list[int] | None = None) -> None:
        try:
            from rusticorn._rusticorn import run_server
        except ImportError as exc:
            msg = (
                "Rust extension not built. Install with: pip install maturin && maturin develop"
            )
            raise RuntimeError(msg) from exc

        app = self._load_application()
        config_dict = self.config.as_dict()
        if sockets:
            config_dict["fd"] = sockets[0]

        if self.config.loop in {"uvloop", "auto"}:
            try:
                import uvloop

                uvloop.install()
            except ImportError:
                pass

        run_server(app, config_dict)

    async def serve(self, sockets: list[int] | None = None) -> None:
        """Run the server in an existing async context."""
        self._validate_interface()
        load_env_file(self.config.env_file)
        setup_logging(
            log_level=self.config.log_level or "info",
            access_log=self.config.access_log,
            log_config=self.config.log_config,
            use_colors=self.config.use_colors,
        )

        if self.config.enable_otel:
            from rusticorn.otel import setup_otel

            setup_otel(self.config)

        try:
            from rusticorn._rusticorn import serve as rust_serve
        except ImportError as exc:
            msg = "Rust extension not built. Run: maturin develop"
            raise RuntimeError(msg) from exc

        app = self._load_application()
        config_dict = self.config.as_dict()
        if sockets:
            config_dict["fd"] = sockets[0]
        await rust_serve(app, config_dict)

    async def shutdown(self) -> None:
        """Signal the Rust core to begin graceful shutdown."""
        try:
            from rusticorn._rusticorn import request_shutdown
        except ImportError:
            return
        request_shutdown()

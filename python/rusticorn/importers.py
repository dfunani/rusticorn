"""Application loading utilities."""

from __future__ import annotations

import importlib
import os
import sys
from typing import Any, Callable


def import_from_string(import_str: str) -> Any:
    """Import an ASGI application from a module:attribute string."""
    module_str, _, attrs_str = import_str.partition(":")
    if not attrs_str:
        msg = f"Import string '{import_str}' must be in format 'module:attribute'"
        raise ImportError(msg)

    try:
        module = importlib.import_module(module_str)
    except ModuleNotFoundError as exc:
        if exc.name != module_str:
            raise exc from None
        msg = f"Could not import module '{module_str}'"
        raise ImportError(msg) from None

    instance = module
    for attr in attrs_str.split("."):
        instance = getattr(instance, attr)

    return instance


def load_app(
    app_str: str,
    *,
    factory: bool = False,
) -> Callable[..., Any]:
    """Load an ASGI application from an import string."""
    app = import_from_string(app_str)
    if factory:
        app = app()
    if not callable(app):
        msg = f"Application object {app_str!r} is not callable"
        raise TypeError(msg)
    return app


def ensure_import_path(cwd: str | None = None, app_dir: str | None = None) -> None:
    """Ensure working directory and optional app_dir are on sys.path."""
    paths: list[str] = []
    if app_dir:
        paths.append(os.path.abspath(app_dir))
    if cwd is None:
        cwd = os.getcwd()
    paths.append(cwd)
    for p in paths:
        if p not in sys.path:
            sys.path.insert(0, p)


def load_env_file(env_file: str | None) -> None:
    """Load environment variables from a .env file if present."""
    if not env_file:
        return
    path = os.path.abspath(env_file)
    if not os.path.isfile(path):
        return
    try:
        from dotenv import load_dotenv

        load_dotenv(path, override=False)
    except ImportError:
        with open(path, encoding="utf-8") as fh:
            for line in fh:
                line = line.strip()
                if not line or line.startswith("#") or "=" not in line:
                    continue
                key, _, value = line.partition("=")
                os.environ.setdefault(key.strip(), value.strip().strip("\"'"))

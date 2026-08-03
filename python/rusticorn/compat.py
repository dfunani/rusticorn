"""Uvicorn-compatible normalization for CLI and env values."""

from __future__ import annotations

import logging

logger = logging.getLogger("rusticorn.compat")

# Uvicorn --http values (parser selection, always HTTP/1.1).
_UVICORN_HTTP_ALIASES = frozenset({"h11", "httptools"})

# Uvicorn --ws implementation names (single Rust WebSocket stack).
_UVICORN_WS_IMPLS = frozenset({"websockets", "wsproto", "websockets-sansio"})


def normalize_http(http: str) -> str:
    """Map uvicorn --http values onto rusticorn protocol modes."""
    value = http.lower().strip()
    if value in _UVICORN_HTTP_ALIASES:
        logger.debug("Mapping uvicorn http=%r to h1", value)
        return "h1"
    if value in {"auto", "h1", "h2"}:
        return value
    msg = f"Unsupported --http value {http!r}; use auto, h1, h2, h11, or httptools"
    raise ValueError(msg)


def normalize_ws(ws: str) -> str:
    """Map uvicorn --ws values onto rusticorn ws modes."""
    value = ws.lower().strip()
    if value in _UVICORN_WS_IMPLS:
        logger.debug("Mapping uvicorn ws=%r to auto", value)
        return "auto"
    if value in {"auto", "none"}:
        return value
    msg = f"Unsupported --ws value {ws!r}; use auto, none, websockets, wsproto, or websockets-sansio"
    raise ValueError(msg)

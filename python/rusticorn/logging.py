"""Structured logging setup."""

from __future__ import annotations

import json
import logging
import logging.config
import sys
from pathlib import Path
from typing import Any


LOGGING_CONFIG: dict[str, Any] = {
    "version": 1,
    "disable_existing_loggers": False,
    "formatters": {
        "default": {
            "format": "%(levelname)s:     %(message)s",
        },
        "access": {
            "format": '%(levelname)s:     %(client_addr)s - "%(request_line)s" %(status_code)s',
        },
    },
    "handlers": {
        "default": {
            "formatter": "default",
            "class": "logging.StreamHandler",
            "stream": "ext://sys.stderr",
        },
        "access": {
            "formatter": "access",
            "class": "logging.StreamHandler",
            "stream": "ext://sys.stdout",
        },
    },
    "loggers": {
        "rusticorn": {"handlers": ["default"], "level": "INFO", "propagate": False},
        "rusticorn.access": {
            "handlers": ["access"],
            "level": "INFO",
            "propagate": False,
        },
    },
}


def _resolve_log_config(log_config: dict[str, Any] | str | None) -> dict[str, Any] | None:
    if log_config is None:
        return None
    if isinstance(log_config, dict):
        return log_config
    path = Path(log_config)
    raw = path.read_text(encoding="utf-8")
    if path.suffix.lower() == ".json":
        result = json.loads(raw)
    else:
        result = json.loads(raw)
    if not isinstance(result, dict):
        msg = "log-config must be a dict or JSON file"
        raise TypeError(msg)
    return result


def setup_logging(
    log_level: str = "info",
    access_log: bool = True,
    log_config: dict[str, Any] | str | None = None,
    use_colors: bool = True,
) -> None:
    """Configure Python-side logging."""
    resolved = _resolve_log_config(log_config)
    if resolved is not None:
        logging.config.dictConfig(resolved)
        return

    config = LOGGING_CONFIG.copy()
    level = log_level.upper()
    config["loggers"]["rusticorn"]["level"] = level
    if not access_log:
        config["loggers"].pop("rusticorn.access", None)
    if not use_colors:
        for fmt in config["formatters"].values():
            if isinstance(fmt, dict) and "()" not in fmt:
                fmt["format"] = fmt.get("format", "").replace("%(", "%(")
    logging.config.dictConfig(config)


def get_logger(name: str = "rusticorn") -> logging.Logger:
    return logging.getLogger(name)

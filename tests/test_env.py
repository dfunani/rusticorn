"""Tests for environment variable overrides and config helpers."""

from __future__ import annotations

import os
import pytest

from rusticorn.config import Config
from rusticorn.env import apply_env_overrides
from rusticorn.server import Server


def test_uvicorn_env_overrides(monkeypatch):
    monkeypatch.setenv("UVICORN_HOST", "0.0.0.0")
    monkeypatch.setenv("UVICORN_PORT", "9001")
    monkeypatch.setenv("UVICORN_WS_PING_INTERVAL", "30")
    monkeypatch.setenv("UVICORN_SERVER_HEADER", "false")
    config = Config(app="tests.integration.apps.echo:app")
    apply_env_overrides(config)
    assert config.host == "0.0.0.0"
    assert config.port == 9001
    assert config.ws_ping_interval == 30.0
    assert config.server_header is False


def test_rusticorn_env_overrides_uvicorn(monkeypatch):
    monkeypatch.setenv("UVICORN_HOST", "127.0.0.1")
    monkeypatch.setenv("RUSTICORN_HOST", "10.0.0.1")
    monkeypatch.setenv("RUSTICORN_METRICS_PATH", "/metrics")
    config = Config(app="tests.integration.apps.echo:app")
    apply_env_overrides(config)
    assert config.host == "10.0.0.1"
    assert config.metrics_path == "/metrics"


def test_web_concurrency(monkeypatch):
    monkeypatch.setenv("WEB_CONCURRENCY", "4")
    config = Config(app="tests.integration.apps.echo:app")
    apply_env_overrides(config)
    assert config.workers == 4


def test_header_env(monkeypatch):
    monkeypatch.setenv("UVICORN_HEADER", "X-Custom: test-value")
    config = Config(app="tests.integration.apps.echo:app")
    apply_env_overrides(config)
    assert ("X-Custom", "test-value") in config.headers


def test_reuse_port_auto_for_workers():
    config = Config(app="tests.integration.apps.echo:app", workers=4)
    assert config.effective_reuse_port() is True


def test_reuse_port_disabled_for_uds():
    config = Config(app="tests.integration.apps.echo:app", workers=4, uds="/tmp/x.sock")
    assert config.effective_reuse_port() is False


def test_wsgi_interface_rejected():
    config = Config(app="tests.integration.apps.echo:app", interface="wsgi")
    with pytest.raises(RuntimeError, match="ASGI3"):
        Server(config).run()

"""Tests for uvicorn-compatible config normalization."""

from __future__ import annotations

import pytest

from rusticorn.compat import normalize_http, normalize_ws
from rusticorn.config import Config


def test_http_aliases():
    assert normalize_http("h11") == "h1"
    assert normalize_http("httptools") == "h1"
    assert normalize_http("h2") == "h2"
    assert normalize_http("auto") == "auto"


def test_http_invalid():
    with pytest.raises(ValueError):
        normalize_http("invalid")


def test_ws_aliases():
    assert normalize_ws("websockets") == "auto"
    assert normalize_ws("wsproto") == "auto"
    assert normalize_ws("websockets-sansio") == "auto"
    assert normalize_ws("none") == "none"


def test_config_serializes_normalized_http_ws():
    config = Config(app="tests.integration.apps.echo:app", http="httptools", ws="wsproto")
    data = config.as_dict()
    assert data["http"] == "h1"
    assert data["ws"] == "auto"

"""Tests for Gunicorn worker integration."""

from __future__ import annotations

import pytest


def test_rusticorn_worker_import():
    pytest.importorskip("gunicorn")
    from rusticorn.workers import RusticornWorker

    assert RusticornWorker is not None
    assert RusticornWorker.CONFIG_KWARGS["loop"] == "auto"


def test_rusticorn_worker_missing_gunicorn():
    from rusticorn import workers

    if workers.RusticornWorker is None:
        pytest.skip("gunicorn not installed")
    assert workers.RusticornWorker is not None

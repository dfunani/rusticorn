"""Prometheus metrics endpoint integration tests."""

from __future__ import annotations

import httpx


def test_metrics_endpoint(metrics_server):
    proc, port = metrics_server
    response = httpx.get(f"http://127.0.0.1:{port}/metrics")
    assert response.status_code == 200
    assert "rusticorn_requests_total" in response.text
    assert "rusticorn_connections_active" in response.text
    assert proc.poll() is None

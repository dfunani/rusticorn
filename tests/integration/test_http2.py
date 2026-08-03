"""HTTP/2 integration tests (requires TLS + h2 extra)."""

from __future__ import annotations

import httpx
import pytest

h2 = pytest.importorskip("h2")


def test_http2_over_tls(http2_server):
    proc, port, cert = http2_server
    with httpx.Client(http2=True, verify=str(cert)) as client:
        response = client.get(f"https://127.0.0.1:{port}/")
    assert response.status_code == 200
    assert response.text == "Hello, Rusticorn!"
    assert response.http_version == "HTTP/2"
    assert proc.poll() is None


def test_http1_still_works_over_tls(http2_server):
    _, port, cert = http2_server
    with httpx.Client(http2=False, verify=str(cert)) as client:
        response = client.get(f"https://127.0.0.1:{port}/")
    assert response.status_code == 200
    assert response.http_version == "HTTP/1.1"

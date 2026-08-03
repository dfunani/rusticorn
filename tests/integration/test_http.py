"""Integration tests for Rusticorn HTTP ASGI server."""

from __future__ import annotations

import httpx


def test_hello(echo_server):
    proc, port = echo_server
    response = httpx.get(f"http://127.0.0.1:{port}/")
    assert response.status_code == 200
    assert response.text == "Hello, Rusticorn!"
    assert proc.poll() is None


def test_echo_post(echo_server):
    _, port = echo_server
    response = httpx.post(
        f"http://127.0.0.1:{port}/echo",
        content=b"rusticorn-test",
    )
    assert response.status_code == 200
    assert response.text == "rusticorn-test"


def test_rust_extension_loaded():
    from rusticorn import rust_version

    assert rust_version() == "0.1.0"

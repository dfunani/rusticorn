"""FastAPI smoke tests against a live Rusticorn server."""

from __future__ import annotations

import httpx
import pytest

fastapi = pytest.importorskip("fastapi")


def test_fastapi_root(fastapi_server):
    _, port = fastapi_server
    response = httpx.get(f"http://127.0.0.1:{port}/")
    assert response.status_code == 200
    assert response.json() == {"message": "hello from fastapi"}


def test_fastapi_health(fastapi_server):
    _, port = fastapi_server
    response = httpx.get(f"http://127.0.0.1:{port}/health")
    assert response.status_code == 200
    assert response.json() == {"status": "ok"}


def test_fastapi_path_params(fastapi_server):
    _, port = fastapi_server
    response = httpx.get(f"http://127.0.0.1:{port}/items/42?q=rust")
    assert response.status_code == 200
    assert response.json() == {"item_id": 42, "q": "rust"}


def test_fastapi_post_json(fastapi_server):
    _, port = fastapi_server
    response = httpx.post(
        f"http://127.0.0.1:{port}/items",
        json={"name": "widget", "price": 9.99},
    )
    assert response.status_code == 200
    assert response.json() == {"name": "widget", "price": 9.99}


def test_fastapi_openapi(fastapi_server):
    _, port = fastapi_server
    response = httpx.get(f"http://127.0.0.1:{port}/openapi.json")
    assert response.status_code == 200
    schema = response.json()
    assert schema["info"]["title"] == "Rusticorn FastAPI Smoke Test"
    assert "/items/{item_id}" in schema["paths"]

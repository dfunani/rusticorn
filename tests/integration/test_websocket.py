"""WebSocket integration tests."""

from __future__ import annotations

import asyncio

import pytest

websockets = pytest.importorskip("websockets")


async def _echo_roundtrip(port: int) -> None:
    async with websockets.connect(f"ws://127.0.0.1:{port}/ws") as ws:
        await ws.send("hello")
        assert await ws.recv() == "hello"
        await ws.send("rusticorn")
        assert await ws.recv() == "rusticorn"


def test_websocket_echo(ws_server):
    proc, port = ws_server
    asyncio.run(_echo_roundtrip(port))
    assert proc.poll() is None

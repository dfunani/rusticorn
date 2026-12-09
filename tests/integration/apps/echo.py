"""Minimal ASGI app — no FastAPI, no magic."""

import json
from typing import Any, Awaitable, Callable

_SUPPORTED_TYPES = {"http"}

type Receive = Callable[[], Awaitable[dict[str, Any]]]
type Send = Callable[[dict[str, Any]], Awaitable[None]]


async def app(scope: dict[str, Any], receive: Receive, send: Send) -> None:
    print(f"Received scope: {scope}")

    # 1. We only handle HTTP (not WebSocket or lifespan yet)
    assert scope["type"] in _SUPPORTED_TYPES

    # 2. Read the request body (might arrive in multiple chunks)
    body = await handle_receive(receive)
    if body is None:
        return

    # 3. Decide what to send back
    if scope["path"] != "/echo":
        return await send_text_response(send, "Hello, Rusticorn!")

    if dict(scope["headers"]).get(b"content-type", b"") == b"application/json":
        data = json.loads(body)
        print(f"Received JSON data: {data}")
        return await send_json_response(send, data)

    return await send_text_response(send, body.decode())


async def handle_receive(receive: Receive) -> bytes | None:
    body = b""
    while True:
        message = await receive()

        if message["type"] == "http.disconnect":
            return

        if message["type"] != "http.request":
            continue

        body += message.get("body", b"")
        if not message.get("more_body", False):
            break

    return body


async def send_json_response(send: Send, data: dict[str, Any]) -> None:
    await send_response(
        send, [(b"content-type", b"application/json")], json.dumps(data).encode()
    )


async def send_text_response(send: Send, text: str) -> None:
    await send_response(send, [(b"content-type", b"text/plain")], text.encode())


async def send_response(
    send: Send, headers: list[tuple[bytes, bytes]], body: bytes, status: int = 200
) -> None:
    await send(
        {
            "type": "http.response.start",
            "status": status,
            "headers": headers,
        }
    )
    await send(
        {
            "type": "http.response.body",
            "body": body,
        }
    )

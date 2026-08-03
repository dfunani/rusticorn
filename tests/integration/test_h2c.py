"""Cleartext HTTP/2 (h2c prior-knowledge) integration tests."""

from __future__ import annotations

import socket

import h2.config
import h2.connection
import h2.events
import pytest

h2 = pytest.importorskip("h2")


def _h2c_get(port: int, path: str = "/") -> tuple[int, bytes]:
    sock = socket.create_connection(("127.0.0.1", port), timeout=5)
    config = h2.config.H2Configuration(client_side=True)
    conn = h2.connection.H2Connection(config=config)
    conn.initiate_connection()
    sock.sendall(conn.data_to_send())
    conn.send_headers(
        stream_id=1,
        headers=[
            (":method", "GET"),
            (":path", path),
            (":authority", f"127.0.0.1:{port}"),
            (":scheme", "http"),
        ],
        end_stream=True,
    )
    sock.sendall(conn.data_to_send())

    body = b""
    status = 0
    ended = False
    while not ended:
        data = sock.recv(65535)
        if not data:
            break
        events = conn.receive_data(data)
        for event in events:
            if isinstance(event, h2.events.ResponseReceived):
                for key, value in event.headers:
                    if key == b":status":
                        status = int(value.decode())
            elif isinstance(event, h2.events.DataReceived):
                body += event.data
                conn.acknowledge_received_data(event.flow_controlled_length, event.stream_id)
            elif isinstance(event, h2.events.StreamEnded):
                ended = True
        sock.sendall(conn.data_to_send())
    sock.close()
    return status, body


def test_h2c_cleartext(h2c_server):
    proc, port = h2c_server
    status, body = _h2c_get(port)
    assert status == 200
    assert body == b"Hello, Rusticorn!"
    assert proc.poll() is None

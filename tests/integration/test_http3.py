"""HTTP/3 integration tests (requires TLS + curl with HTTP/3 support)."""

from __future__ import annotations

import shutil
import subprocess

import pytest

curl = shutil.which("curl")
pytestmark = pytest.mark.skipif(
    curl is None,
    reason="curl not installed",
)


def _curl_supports_http3() -> bool:
    if not curl:
        return False
    result = subprocess.run([curl, "--version"], capture_output=True, text=True, check=False)
    return "HTTP3" in result.stdout or "http3" in result.stdout.lower()


def test_http3_echo(http3_server):
    if not _curl_supports_http3():
        pytest.skip("curl built without HTTP/3 support")

    _, port, _cert = http3_server
    result = subprocess.run(
        [
            curl,
            "--http3-only",
            "-k",
            "--resolve",
            f"localhost:{port}:127.0.0.1",
            f"https://localhost:{port}/",
        ],
        capture_output=True,
        text=True,
        timeout=10,
        check=False,
    )
    assert result.returncode == 0, result.stderr
    assert "Hello, Rusticorn!" in result.stdout

"""Shared fixtures for Rusticorn integration tests."""

from __future__ import annotations

import subprocess
import sys
import time
from collections.abc import Generator
from pathlib import Path

import httpx
import pytest

ROOT = Path(__file__).resolve().parents[2]


def _pythonpath_env() -> dict[str, str]:
    return {
        **subprocess.os.environ,
        "PYTHONPATH": f"{ROOT / 'python'}:{ROOT}",
    }


def _wait_for_server(base_url: str, proc: subprocess.Popen[bytes], timeout: float = 5.0) -> None:
    deadline = time.time() + timeout
    last_error: Exception | None = None
    while time.time() < deadline:
        if proc.poll() is not None:
            stdout, stderr = proc.communicate(timeout=1)
            pytest.fail(
                f"Server exited early.\nstdout: {stdout!r}\nstderr: {stderr!r}"
            )
        try:
            httpx.get(base_url, timeout=0.5, verify=False)
            return
        except Exception as exc:  # noqa: BLE001 - poll until ready
            last_error = exc
            time.sleep(0.1)
    proc.kill()
    stdout, stderr = proc.communicate(timeout=5)
    pytest.fail(
        f"Server failed to start ({last_error}).\nstdout: {stdout!r}\nstderr: {stderr!r}"
    )


def _wait_for_h2c_server(port: int, proc: subprocess.Popen[bytes], timeout: float = 5.0) -> None:
    import h2.config
    import h2.connection

    deadline = time.time() + timeout
    last_error: Exception | None = None
    while time.time() < deadline:
        if proc.poll() is not None:
            stdout, stderr = proc.communicate(timeout=1)
            pytest.fail(
                f"Server exited early.\nstdout: {stdout!r}\nstderr: {stderr!r}"
            )
        try:
            sock = __import__("socket").create_connection(("127.0.0.1", port), timeout=1)
            config = h2.config.H2Configuration(client_side=True)
            conn = h2.connection.H2Connection(config=config)
            conn.initiate_connection()
            sock.sendall(conn.data_to_send())
            sock.close()
            return
        except Exception as exc:  # noqa: BLE001 - poll until ready
            last_error = exc
            time.sleep(0.1)
    proc.kill()
    stdout, stderr = proc.communicate(timeout=5)
    pytest.fail(
        f"h2c server failed to start ({last_error}).\nstdout: {stdout!r}\nstderr: {stderr!r}"
    )


@pytest.fixture
def server_port() -> int:
    """Unique port per test module (override in module if needed)."""
    return 18765


def start_rusticorn(
    app: str,
    port: int,
    *,
    extra_args: list[str] | None = None,
) -> subprocess.Popen[bytes]:
    cmd = [
        sys.executable,
        "-m",
        "rusticorn",
        app,
        "--host",
        "127.0.0.1",
        "--port",
        str(port),
        *(extra_args or []),
    ]
    return subprocess.Popen(
        cmd,
        cwd=str(ROOT),
        env=_pythonpath_env(),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )


@pytest.fixture
def echo_server(server_port: int) -> Generator[tuple[subprocess.Popen[bytes], int], None, None]:
    proc = start_rusticorn("tests.integration.apps.echo:app", server_port)
    _wait_for_server(f"http://127.0.0.1:{server_port}/", proc)
    yield proc, server_port
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


@pytest.fixture
def fastapi_server() -> Generator[tuple[subprocess.Popen[bytes], int], None, None]:
    port = 18766
    proc = start_rusticorn("tests.integration.apps.fastapi_app:app", port)
    _wait_for_server(f"http://127.0.0.1:{port}/health", proc)
    yield proc, port
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


@pytest.fixture(scope="session")
def tls_certificates(tmp_path_factory: pytest.TempPathFactory) -> tuple[Path, Path]:
    cert_dir = tmp_path_factory.mktemp("rusticorn_tls")
    cert = cert_dir / "cert.pem"
    key = cert_dir / "key.pem"
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-keyout",
            str(key),
            "-out",
            str(cert),
            "-days",
            "1",
            "-nodes",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost,IP:127.0.0.1",
        ],
        check=True,
        capture_output=True,
    )
    return cert, key


@pytest.fixture
def http2_server(
    tls_certificates: tuple[Path, Path],
) -> Generator[tuple[subprocess.Popen[bytes], int, Path], None, None]:
    cert, key = tls_certificates
    port = 18771
    proc = start_rusticorn(
        "tests.integration.apps.echo:app",
        port,
        extra_args=[
            "--ssl-certfile",
            str(cert),
            "--ssl-keyfile",
            str(key),
        ],
    )
    _wait_for_server(f"https://127.0.0.1:{port}/", proc)
    yield proc, port, cert
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


@pytest.fixture
def http3_server(
    tls_certificates: tuple[Path, Path],
) -> Generator[tuple[subprocess.Popen[bytes], int, Path], None, None]:
    cert, key = tls_certificates
    port = 18772
    proc = start_rusticorn(
        "tests.integration.apps.echo:app",
        port,
        extra_args=[
            "--ssl-certfile",
            str(cert),
            "--ssl-keyfile",
            str(key),
            "--quic-port",
            str(port),
        ],
    )
    _wait_for_server(f"https://127.0.0.1:{port}/", proc)
    yield proc, port, cert
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


@pytest.fixture
def ws_server() -> Generator[tuple[subprocess.Popen[bytes], int], None, None]:
    port = 18773
    proc = start_rusticorn("tests.integration.apps.ws_echo:app", port)
    _wait_for_server(f"http://127.0.0.1:{port}/", proc)
    yield proc, port
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


@pytest.fixture
def h2c_server() -> Generator[tuple[subprocess.Popen[bytes], int], None, None]:
    port = 18774
    proc = start_rusticorn(
        "tests.integration.apps.echo:app",
        port,
        extra_args=["--http", "h2"],
    )
    _wait_for_h2c_server(port, proc)
    yield proc, port
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()


@pytest.fixture
def metrics_server() -> Generator[tuple[subprocess.Popen[bytes], int], None, None]:
    port = 18775
    proc = start_rusticorn(
        "tests.integration.apps.echo:app",
        port,
        extra_args=["--metrics-path", "/metrics"],
    )
    _wait_for_server(f"http://127.0.0.1:{port}/", proc)
    yield proc, port
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()

# Publishing Rusticorn to PyPI

> See also: [Documentation index](README.md) · [Tutorial](TUTORIAL.md) · [Design doc](DESIGN.md) · [Project README](../README.md)

This guide covers building wheels locally, publishing with GitHub Actions, and releasing a new version.

## Prerequisites

- Python 3.10+
- [Rust](https://rustup.rs/) 1.78+
- [maturin](https://www.maturin.rs/) 1.7+
- PyPI account with an [API token](https://pypi.org/manage/account/token/)
- (Optional) [cibuildwheel](https://cibuildwheel.pypa.io/) for multi-platform wheels

```bash
pip install maturin twine
```

## Project layout

Rusticorn is a **mixed Rust/Python** package:

| Path | Purpose |
|------|---------|
| `crates/rusticorn-py/` | PyO3 extension (`_rusticorn`) |
| `crates/rusticorn-core/` | Rust server core |
| `python/rusticorn/` | Python CLI and config |
| `pyproject.toml` | Package metadata + maturin config |

The native extension is built by maturin from `crates/rusticorn-py/Cargo.toml`.

## Local development install

```bash
cd rusticorn
python3 -m venv .venv
source .venv/bin/activate
pip install -e ".[dev]"
maturin develop --release
```

Verify:

```bash
rusticorn --help
python -c "from rusticorn import rust_version; print(rust_version())"
```

## Build a wheel locally

```bash
maturin build --release
```

Wheels appear in `target/wheels/`. Install one locally:

```bash
pip install target/wheels/rusticorn-*.whl
```

### macOS / Linux notes

- Use `--release` for production wheels.
- On Apple Silicon, build on `aarch64` for arm64 wheels; cross-compile only if you know your toolchain.

### Manylinux (Linux portability)

For Linux wheels that install on most distros, use the maturin manylinux image or cibuildwheel:

```bash
pip install cibuildwheel
cibuildwheel --platform linux
```

Or in CI (see below), use `PyO3/maturin-action` with `manylinux_2_28`.

## Version bump checklist

Keep these in sync before every release:

1. **`pyproject.toml`** — `[project].version`
2. **`Cargo.toml`** (workspace) — `[workspace.package].version`
3. **`python/rusticorn/__init__.py`** — `__version__`
4. Tag in git: `git tag v0.1.0 && git push origin v0.1.0`

Example:

```bash
VERSION=0.1.0
# edit files, then:
git add pyproject.toml Cargo.toml python/rusticorn/__init__.py
git commit -m "Release v${VERSION}"
git tag "v${VERSION}"
git push && git push origin "v${VERSION}"
```

## Upload to PyPI (manual)

### TestPyPI (recommended first)

```bash
maturin build --release
twine upload --repository testpypi target/wheels/*
pip install -i https://test.pypi.org/simple/ rusticorn
```

### Production PyPI

```bash
export TWINE_USERNAME=__token__
export TWINE_PASSWORD=pypi-AgEIcHlwaS5vcmcC...   # your API token

maturin build --release
twine upload target/wheels/*
```

Or let maturin upload directly:

```bash
maturin publish --username __token__ --password "$TWINE_PASSWORD"
```

## GitHub Actions release workflow

Add `.github/workflows/release.yml`:

```yaml
name: Release

on:
  push:
    tags:
      - "v*"

permissions:
  contents: read

jobs:
  build-wheels:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [ubuntu-latest, macos-latest, windows-latest]
        target: [x86_64, aarch64]
        exclude:
          - os: windows-latest
            target: aarch64
    steps:
      - uses: actions/checkout@v4

      - uses: actions/setup-python@v5
        with:
          python-version: "3.12"

      - uses: PyO3/maturin-action@v1
        with:
          target: ${{ matrix.target }}
          args: --release --out dist
          sccache: true
          manylinux: auto

      - uses: actions/upload-artifact@v4
        with:
          name: wheels-${{ matrix.os }}-${{ matrix.target }}
          path: dist

  publish:
    needs: build-wheels
    runs-on: ubuntu-latest
    environment: pypi
    permissions:
      id-token: write
    steps:
      - uses: actions/download-artifact@v4
        with:
          path: dist
          merge-multiple: true

      - uses: pypa/gh-action-pypi-publish@release/v1
```

Configure **Trusted Publishing** on PyPI (recommended over long-lived tokens): link the GitHub repo and environment `pypi`.

## Package metadata tips

Before the first public release, consider updating `pyproject.toml`:

```toml
classifiers = [
    "Development Status :: 4 - Beta",
    ...
]
```

Add project URLs:

```toml
[project.urls]
Homepage = "https://github.com/delalifunani/rusticorn"
Documentation = "https://github.com/delalifunani/rusticorn/tree/main/docs"
Repository = "https://github.com/delalifunani/rusticorn"
Issues = "https://github.com/delalifunani/rusticorn/issues"
```

## Optional: ship Python source via maturin

Current `pyproject.toml` uses maturin without `python-source`. For published wheels, you can bundle the Python package explicitly:

```toml
[tool.maturin]
manifest-path = "crates/rusticorn-py/Cargo.toml"
module-name = "_rusticorn"
python-source = "python"
features = ["pyo3/extension-module"]
```

Then verify the wheel contains both `_rusticorn*.so` and `rusticorn/`:

```bash
unzip -l target/wheels/rusticorn-*.whl
```

## HTTP/2 and HTTP/3

- **HTTP/2** is supported over TLS when `--http auto` (default) or `--http h2`. ALPN negotiates `h2` vs `http/1.1`.
- **HTTP/3 (QUIC)** is available experimentally via `--quic-port` (requires TLS and a curl build with HTTP/3).

## Post-release verification

```bash
pip install rusticorn==0.1.0
rusticorn tests.integration.apps.echo:app --port 8000
curl http://127.0.0.1:8000/
pytest tests/integration -v   # from a git checkout with dev deps
```

## Troubleshooting

| Issue | Fix |
|-------|-----|
| `ImportError: _rusticorn` | Wheel platform tag doesn't match your OS/arch; rebuild or use `maturin develop`. |
| `maturin develop` link errors | Install Python dev headers; on macOS use `python.org` or Homebrew Python with shared lib. |
| Twine 403 | Token scope wrong or version already exists on PyPI. |
| Linux wheel won't install | Build with manylinux (`cibuildwheel` or maturin `--manylinux`). |

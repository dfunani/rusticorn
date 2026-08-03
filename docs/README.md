# Rusticorn documentation

Welcome to the Rusticorn docs. Pick the guide that matches what you want to do.

## I want to…

| Goal | Read this |
|------|-----------|
| **Understand and rebuild the whole project from zero** | [TUTORIAL.md](TUTORIAL.md) — start here if you're learning |
| **Use Rusticorn to run my app** | [../README.md](../README.md) — Quick start & CLI reference |
| **Understand architecture & design trade-offs** | [DESIGN.md](DESIGN.md) — deep technical design doc |
| **Compare to Uvicorn / Hypercorn** | [COMPARISON.md](COMPARISON.md) — honest feature parity |
| **Publish a release to PyPI** | [PYPI.md](PYPI.md) — wheels, CI, versioning |

## Recommended reading order

1. [../README.md](../README.md) — what Rusticorn is, quick start
2. [TUTORIAL.md](TUTORIAL.md) — how it was built, step by step
3. [DESIGN.md](DESIGN.md) — why each piece exists
4. [PYPI.md](PYPI.md) — when you're ready to ship

## Source code map

```
crates/rusticorn-core/     Config, TLS, proxy headers, static files, shutdown
crates/rusticorn-py/       PyO3 bridge, HTTP/WebSocket handlers, Tokio server
python/rusticorn/          CLI (click), Config dataclass, workers, reload
tests/integration/         Live-server smoke tests
```

## Getting help

- Read the [Troubleshooting](TUTORIAL.md#part-13-troubleshooting) section in the tutorial
- Open an issue on GitHub with your OS, Python version, and the exact command you ran

"""Load server configuration from TOML or JSON files."""

from __future__ import annotations

import json
from pathlib import Path
from typing import Any

from rusticorn.config import Config, StaticMap


def _load_raw(path: Path) -> dict[str, Any]:
    text = path.read_text(encoding="utf-8")
    suffix = path.suffix.lower()
    if suffix == ".json":
        data = json.loads(text)
    elif suffix in {".toml", ".tml"}:
        try:
            import tomllib
        except ImportError:
            import tomli as tomllib  # type: ignore[no-redef]
        data = tomllib.loads(text)
    elif suffix == ".py":
        ns: dict[str, Any] = {}
        exec(text, ns)  # noqa: S102 - config files are trusted operator input
        data = ns.get("config") or ns.get("CONFIG") or ns
        if not isinstance(data, dict):
            msg = f"Python config {path} must define a `config` dict"
            raise ValueError(msg)
    else:
        msg = f"Unsupported config format: {path.suffix} (use .toml, .json, or .py)"
        raise ValueError(msg)
    if not isinstance(data, dict):
        msg = "Config file must contain a top-level mapping"
        raise TypeError(msg)
    return data


def _parse_static_maps(raw: list[Any]) -> list[StaticMap]:
    maps: list[StaticMap] = []
    for item in raw:
        if isinstance(item, dict):
            maps.append(
                StaticMap(
                    url_prefix=item["url_prefix"],
                    directory=item["directory"],
                    expires=item.get("expires"),
                )
            )
        elif isinstance(item, str) and ":" in item:
            prefix, directory = item.split(":", 1)
            maps.append(StaticMap(url_prefix=prefix, directory=directory))
    return maps


def config_from_file(path: str | Path, *, app: str | None = None) -> Config:
    """Build a Config from a TOML/JSON/Python config file."""
    data = _load_raw(Path(path))
    if app is not None:
        data["app"] = app
    elif "app" not in data:
        msg = "Config file must include `app` or pass app on the CLI"
        raise ValueError(msg)

    app_str = str(data.pop("app"))
    headers = data.pop("headers", [])
    if headers and isinstance(headers[0], list):
        headers = [tuple(h) for h in headers]

    static_raw = data.pop("static_maps", [])
    static_maps = _parse_static_maps(static_raw) if static_raw else []

    field_names = set(Config.__dataclass_fields__)
    kwargs = {k: v for k, v in data.items() if k in field_names}
    if headers:
        kwargs["headers"] = headers
    if static_maps:
        kwargs["static_maps"] = static_maps
    return Config(app=app_str, **kwargs)

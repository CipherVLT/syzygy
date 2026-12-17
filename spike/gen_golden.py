#!/usr/bin/env python3
"""Write tests/golden/tokens_resolved.json from the Python resolver (the Rust port must match)."""
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "src"))

from syzygy import design  # noqa: E402


def build() -> dict[str, dict[str, str]]:
    out: dict[str, dict[str, str]] = {}
    for scheme in ("dark", "light"):
        for material, backdrop in (("solid", "none"), ("translucent", "compositor"), ("translucent", "none")):
            out[f"{scheme}/{material}/{backdrop}"] = design.resolve(design.Effective(scheme, material, backdrop))
    return out


if __name__ == "__main__":
    target = ROOT / "tests" / "golden" / "tokens_resolved.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(build(), indent=1, sort_keys=True) + "\n")
    print(f"wrote {target}")

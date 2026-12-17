"""Syzygy design system: appearance model + token resolver (pure Python, no Qt).

Three independent axes – see ``tokens.toml`` for the full rules (and for what a Rust
implementation has to match):

* **scheme**   ``system | light | dark``      colours
* **material** ``solid | translucent``        glass is an effect, not a theme
* **backdrop** ``auto | compositor | none``   who does the blurring
"""

from __future__ import annotations

import tomllib
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import Any

TOKENS_PATH = Path(__file__).with_name("tokens.toml")

SCHEME_SYSTEM, SCHEME_LIGHT, SCHEME_DARK = "system", "light", "dark"
MATERIAL_SOLID, MATERIAL_TRANSLUCENT = "solid", "translucent"
BACKDROP_AUTO, BACKDROP_COMPOSITOR, BACKDROP_NONE = "auto", "compositor", "none"

SCHEMES = (SCHEME_SYSTEM, SCHEME_LIGHT, SCHEME_DARK)
MATERIALS = (MATERIAL_SOLID, MATERIAL_TRANSLUCENT)
BACKDROPS = (BACKDROP_AUTO, BACKDROP_COMPOSITOR, BACKDROP_NONE)

LABELS = {
    SCHEME_SYSTEM: "System",
    SCHEME_LIGHT: "Light",
    SCHEME_DARK: "Dark",
    MATERIAL_SOLID: "Solid",
    MATERIAL_TRANSLUCENT: "Translucent",
    BACKDROP_AUTO: "Auto",
    BACKDROP_COMPOSITOR: "Compositor blur",
    BACKDROP_NONE: "None",
}


@dataclass(frozen=True)
class Appearance:
    """What the user chose. ``Effective`` is what that means on this desktop right now."""

    scheme: str = SCHEME_SYSTEM
    material: str = MATERIAL_TRANSLUCENT
    backdrop: str = BACKDROP_AUTO

    def validated(self) -> Appearance:
        return Appearance(
            self.scheme if self.scheme in SCHEMES else SCHEME_SYSTEM,
            self.material if self.material in MATERIALS else MATERIAL_TRANSLUCENT,
            self.backdrop if self.backdrop in BACKDROPS else BACKDROP_AUTO,
        )


@dataclass(frozen=True)
class Effective:
    scheme: str  # light | dark
    material: str  # solid | translucent
    backdrop: str  # compositor | none   (always "none" for solid)

    @property
    def dark(self) -> bool:
        return self.scheme == SCHEME_DARK

    @property
    def translucent(self) -> bool:
        return self.material == MATERIAL_TRANSLUCENT


def effective(
    appearance: Appearance,
    *,
    system_dark: bool | None,
    compositor_blur: bool | None,
    window_can_be_translucent: bool = True,
) -> Effective:
    """Collapse the user's choices into concrete values (steps 1–2 of the algorithm).

    ``system_dark`` / ``compositor_blur`` are ``None`` when unknown: dark, and "no blur" (an
    unknown desktop gets the nearly-opaque tint rather than a risk of double blur).
    ``window_can_be_translucent`` is False when the window was created opaque at startup.
    """
    a = appearance.validated()
    if a.scheme == SCHEME_SYSTEM:
        scheme = SCHEME_LIGHT if system_dark is False else SCHEME_DARK
    else:
        scheme = a.scheme
    material = a.material if window_can_be_translucent else MATERIAL_SOLID
    if material == MATERIAL_SOLID:
        return Effective(scheme, MATERIAL_SOLID, BACKDROP_NONE)
    if a.backdrop == BACKDROP_AUTO:
        backdrop = BACKDROP_COMPOSITOR if compositor_blur else BACKDROP_NONE
    else:
        backdrop = a.backdrop
    return Effective(scheme, MATERIAL_TRANSLUCENT, backdrop)


@lru_cache(maxsize=1)
def load_tokens() -> dict[str, Any]:
    with TOKENS_PATH.open("rb") as fh:
        data = tomllib.load(fh)
    if data.get("schema") != 1:
        raise ValueError(f"unsupported tokens.toml schema: {data.get('schema')!r}")
    return data


def window_alpha(eff: Effective) -> float:
    return float(load_tokens()["backdrop"][eff.backdrop][eff.scheme])


def _rgba(hex_color: str, alpha: float) -> str:
    h = hex_color.lstrip("#")
    r, g, b = (int(h[i : i + 2], 16) for i in (0, 2, 4))
    return f"rgba({r}, {g}, {b}, {alpha:g})"


def resolve(eff: Effective) -> dict[str, str]:
    """All tokens as ready-to-use CSS/QSS strings for the effective appearance."""
    tokens = load_tokens()["scheme"][eff.scheme]["tokens"]
    out: dict[str, str] = {}
    for name, value in tokens.items():
        if isinstance(value, str):
            out[name] = value
        elif not eff.translucent:
            out[name] = value["solid"]
        elif "a" not in value:
            out[name] = value["glass"]
        else:
            alpha = window_alpha(eff) if value["a"] == "window" else float(value["a"])
            out[name] = _rgba(value["glass"], alpha)
    return out


def scheme_is_dark(scheme: str) -> bool:
    return bool(load_tokens()["scheme"][scheme]["dark"])

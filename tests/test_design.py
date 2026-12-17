"""Design tokens + the three appearance axes (pure Python)."""

from __future__ import annotations

import re
import tomllib
from pathlib import Path

import pytest

from syzygy import design
from syzygy.design import Appearance, Effective

QSS_VARS = re.compile(r"\$([a-z_]+)")
THEME_PY = Path(__file__).parents[1] / "src/syzygy/ui/theme.py"


def eff(scheme="dark", material="translucent", backdrop="compositor") -> Effective:
    return Effective(scheme, material, backdrop)


def test_both_schemes_define_the_same_tokens():
    tokens = design.load_tokens()["scheme"]
    assert set(tokens["dark"]["tokens"]) == set(tokens["light"]["tokens"])


def test_every_qss_variable_is_a_token():
    names = set(design.load_tokens()["scheme"]["dark"]["tokens"])
    used = set(QSS_VARS.findall(THEME_PY.read_text()))
    assert used - names == set(), used - names


@pytest.mark.parametrize("scheme", ["light", "dark"])
@pytest.mark.parametrize("material,backdrop", [("solid", "none"), ("translucent", "compositor"),
                                               ("translucent", "none")])
def test_all_combinations_resolve_to_valid_colours(scheme, material, backdrop):
    colour = re.compile(r"^(#[0-9a-f]{6}|rgba\(\d+, \d+, \d+, [0-9.]+\)|\d+px)$")
    for name, value in design.resolve(eff(scheme, material, backdrop)).items():
        assert colour.match(value), (name, value)


def test_solid_has_no_transparency_in_surfaces():
    t = design.resolve(eff("dark", "solid", "none"))
    for name in ("window_bg", "surface", "input_bg", "sidebar_bg", "terminal_bg"):
        assert t[name].startswith("#"), name
    assert t["root_radius"] == "0px"


def test_glass_is_independent_of_scheme():
    for scheme in ("light", "dark"):
        t = design.resolve(eff(scheme, "translucent", "compositor"))
        assert t["window_bg"].startswith("rgba(") and t["root_radius"] == "14px"
    assert design.resolve(eff("light"))["text"] != design.resolve(eff("dark"))["text"]


def test_window_alpha_comes_from_the_backdrop():
    comp = design.resolve(eff("dark", "translucent", "compositor"))["window_bg"]
    none = design.resolve(eff("dark", "translucent", "none"))["window_bg"]
    assert comp.endswith("0.8)") and none.endswith("0.93)")
    assert design.window_alpha(eff("light", backdrop="none")) > design.window_alpha(eff("light"))


def test_one_translucent_layer_rule():
    """Washes stay light, the no-blur tint is nearly opaque, popups are always opaque."""
    data = design.load_tokens()
    for scheme in ("dark", "light"):
        for name, value in data["scheme"][scheme]["tokens"].items():
            if isinstance(value, dict) and isinstance(value.get("a"), float):
                assert value["a"] <= 0.90, (scheme, name)
                if name not in ("terminal_bg",):
                    assert value["a"] <= 0.85, (scheme, name)
        for opaque in ("popup_bg", "tooltip_bg", "dialog_bg", "dialog_border"):
            assert isinstance(data["scheme"][scheme]["tokens"][opaque], str)
    assert data["backdrop"]["none"]["dark"] >= 0.9 and data["backdrop"]["none"]["light"] >= 0.9
    assert data["backdrop"]["compositor"]["dark"] < data["backdrop"]["none"]["dark"]


def test_tokens_file_is_plain_toml():
    with design.TOKENS_PATH.open("rb") as fh:
        assert tomllib.load(fh)["schema"] == 1


# ------------------------------------------------------------------- effective()
def test_user_facing_names():
    assert design.LABELS["light"] == "Light" and design.LABELS["dark"] == "Dark"
    assert "mocha" not in " ".join(design.LABELS.values()).lower()
    assert "glass" not in " ".join(design.LABELS.values()).lower()


def test_system_scheme_follows_os_and_defaults_to_dark():
    a = Appearance("system", "solid", "auto")
    assert design.effective(a, system_dark=False, compositor_blur=None).scheme == "light"
    assert design.effective(a, system_dark=True, compositor_blur=None).scheme == "dark"
    assert design.effective(a, system_dark=None, compositor_blur=None).scheme == "dark"


@pytest.mark.parametrize("scheme", ["light", "dark"])
def test_glass_works_with_either_scheme_and_with_none(scheme):
    for material in ("solid", "translucent"):
        e = design.effective(Appearance(scheme, material, "auto"), system_dark=None,
                             compositor_blur=True)
        assert e.scheme == scheme and e.material == material


def test_auto_backdrop():
    a = Appearance("dark", "translucent", "auto")
    assert design.effective(a, system_dark=None, compositor_blur=True).backdrop == "compositor"
    assert design.effective(a, system_dark=None, compositor_blur=False).backdrop == "none"
    # unknown desktop -> no blur assumed (never risk a double blur)
    assert design.effective(a, system_dark=None, compositor_blur=None).backdrop == "none"


def test_manual_backdrop_overrides_detection():
    a = Appearance("dark", "translucent", "compositor")
    assert design.effective(a, system_dark=None, compositor_blur=False).backdrop == "compositor"
    a = Appearance("dark", "translucent", "none")
    assert design.effective(a, system_dark=None, compositor_blur=True).backdrop == "none"


def test_solid_ignores_backdrop_and_opaque_window_forces_solid():
    e = design.effective(Appearance("dark", "solid", "compositor"), system_dark=None,
                         compositor_blur=True)
    assert e.backdrop == "none" and not e.translucent
    e = design.effective(Appearance("dark", "translucent", "auto"), system_dark=None,
                         compositor_blur=True, window_can_be_translucent=False)
    assert e.material == "solid"


def test_invalid_values_fall_back_to_defaults():
    assert Appearance("mocha", "glass", "hyprland").validated() == Appearance()


# ------------------------------------------------------------------- legibility
def _lin(c: float) -> float:
    c /= 255
    return c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4


def _lum(rgb: tuple[float, ...]) -> float:
    r, g, b = rgb
    return 0.2126 * _lin(r) + 0.7152 * _lin(g) + 0.0722 * _lin(b)


def _rgb(h: str) -> tuple[int, int, int]:
    h = h.lstrip("#")
    return int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)


def _contrast(a: tuple[float, ...], b: tuple[float, ...]) -> float:
    la, lb = _lum(a), _lum(b)
    return (max(la, lb) + 0.05) / (min(la, lb) + 0.05)


@pytest.mark.parametrize("scheme", ["light", "dark"])
@pytest.mark.parametrize("backdrop", ["compositor", "none"])
def test_text_stays_legible_over_the_worst_desktop(scheme, backdrop):
    """Window root over a pure black and a pure white desktop: body text >= 4.5:1."""
    e = eff(scheme, "translucent", backdrop)
    tokens = design.resolve(e)
    base = _rgb(design.load_tokens()["scheme"][scheme]["tokens"]["window_bg"]["glass"])
    alpha = design.window_alpha(e)
    for desktop in ((0, 0, 0), (255, 255, 255)):
        bg = tuple(alpha * b + (1 - alpha) * d for b, d in zip(base, desktop, strict=True))
        assert _contrast(_rgb(tokens["text"]), bg) >= 4.5, (scheme, backdrop, desktop)
        assert _contrast(_rgb(tokens["subtext"]), bg) >= 3.0, (scheme, backdrop, desktop)


def test_rust_golden_file_is_current():
    """spike/common's Rust resolver is tested against this file: regenerate with
    ``python spike/gen_golden.py`` after editing tokens.toml."""
    import importlib.util
    import json

    root = Path(__file__).parents[1]
    spec = importlib.util.spec_from_file_location("gen_golden", root / "spike/gen_golden.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    golden = json.loads((root / "tests/golden/tokens_resolved.json").read_text())
    assert golden == module.build()

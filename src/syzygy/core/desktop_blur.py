"""Does the desktop already blur Syzygy's window?  (pure Python, no Qt)

A Wayland client cannot blur what is behind its window – only the compositor can. If Syzygy
adds its own see-through layers on top of a compositor that already blurs, the result is a
muddy double effect, so the *Auto* backdrop asks this module first.

``BlurReport.blur`` is a tri-state: ``True`` (known to blur), ``False`` (known not to) or
``None`` (can't tell – treated like "no blur" by the theme). Detection is deliberately
conservative and cheap: environment, config-file parsing, and at most one short subprocess.

Supported: mangowm/mangowc (``blur=`` + ``noblur`` window rules in ``config.conf``),
Hyprland (``hyprctl``), GNOME and KDE (no blur for plain client windows); anything else is
reported as unknown.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from pathlib import Path

APP_ID = "syzygy"  # Wayland app-id (QGuiApplication desktop file name)

Runner = Callable[[list[str]], str | None]
Reader = Callable[[Path], str | None]


@dataclass(frozen=True)
class BlurReport:
    blur: bool | None
    desktop: str  # normalised name, "" when unknown
    detail: str  # one human-readable line for the Appearance dialog


def _run(argv: list[str]) -> str | None:
    try:
        proc = subprocess.run(argv, capture_output=True, text=True, timeout=0.8, check=False)
    except (OSError, subprocess.SubprocessError):
        return None
    return proc.stdout if proc.returncode == 0 else None


def _read(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def _proc_names() -> set[str]:
    names: set[str] = set()
    try:
        for entry in Path("/proc").iterdir():
            if entry.name.isdigit():
                try:
                    names.add((entry / "comm").read_text().strip())
                except OSError:
                    continue
    except OSError:
        pass
    return names


# ------------------------------------------------------------------ desktop identification
def identify_desktop(env: Mapping[str, str], proc_names: Callable[[], set[str]] = _proc_names) -> str:
    words = " ".join(
        env.get(k, "") for k in ("XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "DESKTOP_SESSION")
    ).lower()
    if "mango" in words:
        return "mangowm"
    if env.get("HYPRLAND_INSTANCE_SIGNATURE") or "hyprland" in words:
        return "hyprland"
    if "kde" in words or "plasma" in words:
        return "kde"
    if "gnome" in words:
        return "gnome"
    if env.get("NIRI_SOCKET") or "niri" in words:
        return "niri"
    if env.get("SWAYSOCK") or "sway" in words:
        return "sway"
    # Bare wlroots sessions often set no XDG_CURRENT_DESKTOP at all.
    if env.get("WAYLAND_DISPLAY"):
        procs = proc_names()
        if procs & {"mango", "mangowc", "mangowm"}:
            return "mangowm"
    return ""


# ------------------------------------------------------------------------- mangowm
def _mango_config_files(env: Mapping[str, str]) -> list[Path]:
    home = Path(env.get("HOME", "~")).expanduser()
    base = Path(env.get("XDG_CONFIG_HOME") or home / ".config")
    return [base / "mango" / "config.conf", Path("/etc/mango/config.conf")]


def parse_mango_config(
    path: Path, read: Reader = _read, *, _depth: int = 0
) -> list[tuple[str, str]]:
    """Ordered ``(key, value)`` pairs; follows ``source=`` includes a few levels deep."""
    text = read(path)
    if text is None:
        return []
    pairs: list[tuple[str, str]] = []
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, _, value = line.partition("=")
        key = key.strip().lower()
        value = re.split(r"\s+#", value, maxsplit=1)[0].strip()
        if key == "source" and _depth < 3:
            pairs.extend(parse_mango_config(Path(value).expanduser(), read, _depth=_depth + 1))
        else:
            pairs.append((key, value))
    return pairs


def _mango_rule_blocks_blur(value: str) -> bool:
    """A ``windowrule=noblur:1,appid:<regex>`` that matches Syzygy's app-id."""
    params: dict[str, str] = {}
    for part in value.split(","):
        k, _, v = part.partition(":")
        params[k.strip().lower()] = v.strip()
    if params.get("noblur") != "1" or "appid" not in params:
        return False
    try:
        return re.search(params["appid"], APP_ID) is not None
    except re.error:
        return False


def detect_mangowm(env: Mapping[str, str], read: Reader = _read) -> BlurReport:
    for path in _mango_config_files(env):
        pairs = parse_mango_config(path, read)
        if not pairs:
            continue
        blur = False  # mango's default is blur=0
        for key, value in pairs:
            if key == "blur":
                blur = value.strip() == "1"
        if not blur:
            return BlurReport(False, "mangowm", f"mangowm: blur=0 in {path}")
        for key, value in pairs:
            if key == "windowrule" and _mango_rule_blocks_blur(value):
                return BlurReport(False, "mangowm", f"mangowm: noblur rule matches '{APP_ID}'")
        return BlurReport(True, "mangowm", f"mangowm: blur=1 in {path}")
    return BlurReport(False, "mangowm", "mangowm: no config.conf found (blur defaults to off)")


# ------------------------------------------------------------------------- hyprland
def detect_hyprland(run: Runner = _run) -> BlurReport:
    out = run(["hyprctl", "-j", "getoption", "decoration:blur:enabled"])
    if out is None:
        return BlurReport(None, "hyprland", "Hyprland: hyprctl unavailable")
    try:
        enabled = int(json.loads(out)["int"]) == 1
    except (ValueError, KeyError, TypeError):
        return BlurReport(None, "hyprland", "Hyprland: could not read decoration:blur:enabled")
    state = "on" if enabled else "off"
    return BlurReport(enabled, "hyprland", f"Hyprland: decoration:blur:enabled is {state}")


# ------------------------------------------------------------------------- others
def detect_blur(
    env: Mapping[str, str] | None = None,
    *,
    run: Runner = _run,
    read: Reader = _read,
    proc_names: Callable[[], set[str]] = _proc_names,
) -> BlurReport:
    env = os.environ if env is None else env
    desktop = identify_desktop(env, proc_names)
    if desktop == "mangowm":
        return detect_mangowm(env, read)
    if desktop == "hyprland":
        return detect_hyprland(run)
    if desktop == "gnome":
        return BlurReport(False, "gnome", "GNOME does not blur ordinary application windows")
    if desktop == "kde":
        return BlurReport(
            None,
            "kde",
            "KDE: KWin only blurs windows that request it, and Qt for Python can't; unknown",
        )
    if desktop in ("sway", "niri"):
        return BlurReport(None, desktop, f"{desktop}: blur state can't be queried; unknown")
    return BlurReport(None, "", "Unknown desktop: can't tell whether it blurs windows")


_cached: BlurReport | None = None


def detect_blur_cached(*, refresh: bool = False) -> BlurReport:
    global _cached
    if _cached is None or refresh:
        _cached = detect_blur()
    return _cached

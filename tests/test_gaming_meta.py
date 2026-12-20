"""Gaming Meta: Lutris/Wayland runtime deps, probe states, generated script."""

from __future__ import annotations

import subprocess

import pytest

from syzygy.core import tweaks
from syzygy.core.models import CommandResult


def _rpm_output(installed: list[str]) -> str:
    """Fake `rpm -q --qf %{NAME}.%{ARCH}` output for the given NAME[.ARCH] specs."""
    lines = []
    for spec in installed:
        lines.append(spec if spec.endswith((".i686", ".x86_64", ".noarch")) else f"{spec}.x86_64")
    return "\n".join(lines) + "\n"


@pytest.fixture
def fake_rpm(monkeypatch):
    def install(specs: list[str]) -> None:
        out = _rpm_output(specs)
        monkeypatch.setattr(tweaks.runner, "run",
                            lambda cmd, **kw: CommandResult(True, 0, out, "", list(cmd)))
    return install


ENV = tweaks._Env(rpmfusion_free=True, rpmfusion_nonfree=True, flathub=True)


def test_runtime_includes_lutris_and_wayland_deps():
    for pkg in ("xrandr", "xorg-x11-server-Xwayland", "vulkan-tools", "vulkan-loader.i686",
                "mesa-vulkan-drivers", "mesa-vulkan-drivers.i686", "mesa-dri-drivers.i686"):
        assert pkg in tweaks.GAMING_RUNTIME
    assert "lutris" in tweaks.GAMING_PACKAGES
    # Slim-distro gaps that stopped Lutris on Perihelion (certifi import, lspci, 7za, xrandr):
    for pkg in ("python3-certifi", "pciutils", "7zip-standalone"):
        assert pkg in tweaks.GAMING_RUNTIME
    assert "p7zip" not in tweaks.GAMING_OPTIONAL


def test_script_installs_everything_in_one_transaction(monkeypatch):
    monkeypatch.setattr(tweaks.shutil, "which", lambda b: "/usr/bin/dnf5" if b == "dnf5" else None)
    script = tweaks.cmd_install_gaming_meta()[2]
    install_line = next(ln for ln in script.splitlines() if " install -y --skip-unavailable " in ln
                        and "lutris" in ln)
    for pkg in (*tweaks.GAMING_PACKAGES, *tweaks.GAMING_RUNTIME, *tweaks.GAMING_OPTIONAL):
        assert pkg in install_line.split()
    assert "rpmfusion-nonfree-release" in script and "rpmfusion-free-release" in script
    assert subprocess.run(["bash", "-n", "-c", script]).returncode == 0


def test_lutris_without_xrandr_offers_complete_install(fake_rpm):
    # The reported bug: lutris installed, xrandr missing → used to show a locked "Active".
    fake_rpm([*tweaks.GAMING_PACKAGES, *(p for p in tweaks.GAMING_RUNTIME if p != "xrandr")])
    state = tweaks._probe_gaming(ENV)
    assert state.active
    assert state.note.startswith("Missing: xrandr")  # tweaks_tab → "Complete install"
    assert "Lutris won't start" in state.note


def test_lutris_without_certifi_is_flagged(fake_rpm):
    fake_rpm([*tweaks.GAMING_PACKAGES, *(p for p in tweaks.GAMING_RUNTIME if p != "python3-certifi")])
    state = tweaks._probe_gaming(ENV)
    assert "python3-certifi" in state.note and "Lutris won't start without python3-certifi" in state.note


def test_64bit_mesa_does_not_satisfy_i686(fake_rpm):
    specs = [*tweaks.GAMING_PACKAGES, *tweaks.GAMING_RUNTIME]
    specs = ["mesa-vulkan-drivers.x86_64" if s == "mesa-vulkan-drivers.i686" else s for s in specs]
    fake_rpm(specs)
    state = tweaks._probe_gaming(ENV)
    assert state.active and "mesa-vulkan-drivers.i686" in state.note


def test_everything_present_is_active_without_note(fake_rpm):
    fake_rpm([*tweaks.GAMING_PACKAGES, *tweaks.GAMING_RUNTIME])
    assert tweaks._probe_gaming(ENV) == tweaks.TweakState(active=True)


def test_optional_packages_never_block_active(fake_rpm):
    fake_rpm([*tweaks.GAMING_PACKAGES, *tweaks.GAMING_RUNTIME])  # no 7zip / i686 gamemode
    assert tweaks._probe_gaming(ENV).note == ""


def test_fresh_system_mentions_rpmfusion(fake_rpm):
    fake_rpm([])
    env = tweaks._Env(rpmfusion_free=False, rpmfusion_nonfree=False, flathub=False)
    state = tweaks._probe_gaming(env)
    assert not state.active and state.available
    assert "RPM Fusion" in state.note and state.warning
    assert "Missing" not in state.note  # nothing installed yet → plain "Install"


def test_card_mentions_flatpak_alternative():
    reg = tweaks.build_registry(lambda: ENV)
    gaming = next(t for t in reg if t.id == "gaming")
    assert tweaks.LUTRIS_FLATPAK in gaming.description and "xrandr" in gaming.description
    assert [t.id for t in reg] == ["dnf-speed", "codecs", "gaming", "protonup", "cachyos",
                                   "nvidia-headers", "hyprland"]

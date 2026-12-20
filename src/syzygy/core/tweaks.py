"""One-click system tweaks: definitions, live state detection, commands – pure logic, no Qt."""

from __future__ import annotations

import logging
import platform
import shutil
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path

from syzygy.core.devices import get_secure_boot_state
from syzygy.core.system import runner

logger = logging.getLogger(__name__)

CPUINFO = Path("/proc/cpuinfo")
# x86-64-v3 = Haswell-class: the CachyOS COPR kernel is built for it.
_X86_64_V3_FLAGS = {"avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "movbe", "xsave"}

GAMING_PACKAGES = ("steam", "lutris", "gamemode", "mangohud", "gamescope", "protontricks", "wine")
# Host runtime the gaming RPMs expect but don't (reliably) pull in. Checked by the probe, so an
# install where e.g. `lutris` is present but `xrandr` is not shows "Complete install":
#  * xrandr – Lutris shells out to it for display detection and fails to start without it
#    (TypeError on launch, lutris/lutris#6707; Arch added it as a hard dep for the same reason);
#  * XWayland – Lutris (GTK/X11 paths), Wine and most launchers need it on Wayland compositors;
#  * Vulkan loader + Mesa Vulkan/DRI, 64- and 32-bit – DXVK/VKD3D and 32-bit Wine games;
#  * vulkan-tools (vulkaninfo) – used to diagnose Vulkan in Lutris/Steam;
#  * cabextract, unzip – used by Lutris installer scripts;
#  * python3-certifi – Lutris refuses to start without it ("No module named 'certifi'");
#  * pciutils (lspci) – GPU detection; 7zip-standalone (7za) – Lutris unpacks its runtime with it.
# Slim distros (Perihelion) ship none of these, so they are probed, not optional.
GAMING_RUNTIME = (
    "xrandr", "python3-certifi", "pciutils", "7zip-standalone", "xorg-x11-server-Xwayland",
    "vulkan-tools", "vulkan-loader", "vulkan-loader.i686",
    "mesa-vulkan-drivers", "mesa-vulkan-drivers.i686", "mesa-dri-drivers.i686",
    "cabextract", "unzip",
)
# Installed best-effort only (not probed): 32-bit GameMode/MangoHud for 32-bit games.
GAMING_OPTIONAL = ("gamemode.i686", "mangohud.i686")
LUTRIS_FLATPAK = "net.lutris.Lutris"
CODEC_EXTRAS = ("gstreamer1-plugins-bad-freeworld", "gstreamer1-plugins-ugly",
                "gstreamer1-plugin-libav", "lame")
# Explicit PCM / WAV coverage: GStreamer base+good (audioconvert, wavparse/wavenc, rawaudio),
# SoX for converting/resampling PCM, libsndfile tools for WAV/AIFF/FLAC PCM inspection.
PCM_PACKAGES = ("gstreamer1-plugins-base", "gstreamer1-plugins-good", "sox",
                "libsndfile-utils")
# Requested alongside codecs: obs-build and 32-bit (multilib) runtime/devel libraries.
# (CMake/Ninja are omitted: the Perihelion base image ships them.)
CODEC_TOOLING = ("obs-build",
                 "glibc-devel.i686", "libgcc.i686", "libstdc++.i686", "libstdc++-devel.i686")
# Everything the codecs probe checks besides ffmpeg itself.
CODEC_CHECKED = (*PCM_PACKAGES, *CODEC_TOOLING)
# Build prerequisites for NVIDIA's official .run installer (production branch). Deliberately no
# driver, akmods or RPM Fusion/COPR NVIDIA packages – the user runs the .run installer later.
NVIDIA_HEADER_PACKAGES = ("kernel-devel", "kernel-headers", "gcc", "make", "dkms", "acpid",
                          "libglvnd-glx", "libglvnd-opengl", "libglvnd-devel", "pkgconfig",
                          "libxcb", "egl-wayland")
# Checked for the Active badge (exact package names; "pkgconfig" is only a virtual provide).
NVIDIA_KEY_PACKAGES = ("kernel-devel", "kernel-headers", "gcc", "make", "dkms")
HYPRLAND_PACKAGES = ("hyprland", "waybar", "wofi", "swaync", "grim", "slurp", "wl-clipboard",
                     "xdg-desktop-portal-hyprland", "xdg-desktop-portal-gtk", "hyprpicker")


def _dnf() -> str:
    return "dnf5" if shutil.which("dnf5") else "dnf"


def _skip_unavailable() -> str:
    """Install what exists, don't fail the whole transaction on one missing package."""
    return "--skip-unavailable" if shutil.which("dnf5") else "--setopt=strict=False"


def _ensure_rpmfusion(*, nonfree: bool) -> str:
    """Shell snippet that installs RPM Fusion release packages only when missing."""
    # $(rpm -E %fedora) is evaluated on the target (as RPM Fusion's docs do) – correct even
    # on spins whose os-release VERSION_ID isn't the Fedora release number.
    version = "$(rpm -E %fedora)"
    lines = []
    kinds = ("free", "nonfree") if nonfree else ("free",)
    for kind in kinds:
        url = (f"https://mirrors.rpmfusion.org/{kind}/fedora/"
               f"rpmfusion-{kind}-release-{version}.noarch.rpm")
        lines.append(
            f"rpm -q rpmfusion-{kind}-release >/dev/null 2>&1 || "
            f"{{ echo 'Enabling RPM Fusion {kind.title()}…'; {_dnf()} install -y {url}; }}"
        )
    return "\n".join(lines)


# ---------------------------------------------------------------------- probes
def is_copr_enabled(copr_slug: str) -> bool:
    safe = copr_slug.replace("/", ":")
    repo_dir = Path("/etc/yum.repos.d")
    if not repo_dir.exists(): return False
    for path in repo_dir.glob("*.repo"):
        name = path.name.lower()
        if safe.lower() in name or copr_slug.lower().replace("/", ".") in name: return True
        try:
            if copr_slug.lower() in path.read_text(encoding="utf-8", errors="ignore").lower(): return True
        except Exception: continue
    return False

def is_rpm_installed(pkg: str) -> bool:
    return runner.run(["rpm", "-q", pkg], timeout=8).returncode == 0

def installed_rpms(names: tuple[str, ...]) -> set[str]:
    """One rpm call for many names instead of N subprocesses."""
    result = runner.run(["rpm", "-q", "--qf", "%{NAME}\n", *names], timeout=15)
    return {ln.strip() for ln in result.stdout.splitlines() if ln.strip() in names}

def installed_rpm_specs(specs: tuple[str, ...]) -> set[str]:
    """Like installed_rpms, but understands NAME.ARCH specs (e.g. 'libgcc.i686')."""
    result = runner.run(["rpm", "-q", "--qf", "%{NAME}.%{ARCH}\n", *specs], timeout=15)
    seen = {ln.strip() for ln in result.stdout.splitlines() if ln.strip()}
    names = {entry.rsplit(".", 1)[0] for entry in seen}
    arch_suffixes = (".i686", ".x86_64", ".noarch", ".aarch64")
    return {s for s in specs if (s in seen if s.endswith(arch_suffixes) else s in names)}

def is_flatpak_installed(app_id: str) -> bool:
    return runner.run(["flatpak", "info", app_id], timeout=8).returncode == 0

def is_dnf_fast_mirrors_enabled() -> bool:
    conf = Path("/etc/dnf/dnf.conf")
    if not conf.exists(): return False
    try:
        text = conf.read_text(encoding="utf-8", errors="ignore").lower()
        return "max_parallel_downloads" in text and "fastestmirror" in text
    except Exception: return False

def cpu_supports_x86_64_v3(cpuinfo: Path = CPUINFO) -> bool:
    try:
        for line in cpuinfo.read_text(encoding="utf-8", errors="ignore").splitlines():
            if line.startswith("flags"):
                flags = set(line.partition(":")[2].split())
                # lzcnt is reported as "abm" on many CPUs
                return _X86_64_V3_FLAGS <= flags and ("abm" in flags or "lzcnt" in flags)
    except OSError:
        pass
    return False


# ---------------------------------------------------------------------- commands
def cmd_set_dnf_parallel_downloads() -> list[str]:
    script = r'''set -e
CONF=/etc/dnf/dnf.conf
if ! grep -q '^max_parallel_downloads=' "$CONF" 2>/dev/null; then echo 'max_parallel_downloads=10' >> "$CONF"
else sed -i 's/^max_parallel_downloads=.*/max_parallel_downloads=10/' "$CONF"; fi
if ! grep -q '^fastestmirror=' "$CONF" 2>/dev/null; then echo 'fastestmirror=True' >> "$CONF"
else sed -i 's/^fastestmirror=.*/fastestmirror=True/' "$CONF"; fi
echo "Updated $CONF:"; grep -E '^(max_parallel_downloads|fastestmirror)=' "$CONF"'''
    return ["bash", "-c", script]

def cmd_install_multimedia_codecs() -> list[str]:
    dnf = _dnf()
    script = f"""set -e
{_ensure_rpmfusion(nonfree=False)}
if rpm -q ffmpeg-free >/dev/null 2>&1; then
    {dnf} swap -y ffmpeg-free ffmpeg --allowerasing
else
    {dnf} install -y ffmpeg --allowerasing
fi
{dnf} upgrade -y @multimedia --setopt=install_weak_deps=False \\
    --exclude=PackageKit-gstreamer-plugin || echo "(multimedia group update skipped)"
{dnf} install -y {_skip_unavailable()} {" ".join((*CODEC_EXTRAS, *CODEC_CHECKED))}"""
    return ["bash", "-c", script]

def cmd_install_gaming_meta() -> list[str]:
    packages = " ".join((*GAMING_PACKAGES, *GAMING_RUNTIME, *GAMING_OPTIONAL))
    script = f"""set -e
{_ensure_rpmfusion(nonfree=True)}
{_dnf()} install -y {_skip_unavailable()} {packages}
if command -v xrandr >/dev/null 2>&1; then
    echo "xrandr present – Lutris display detection OK"
else
    echo "WARNING: xrandr is still missing – Lutris may fail to start." >&2
fi
if python3 -c "import certifi" >/dev/null 2>&1; then
    echo "python3-certifi present – Lutris can import it"
else
    echo "WARNING: python3 'certifi' is still missing – Lutris will not start." >&2
fi"""
    return ["bash", "-c", script]

def cmd_install_protonup_qt() -> list[str]:
    return ["flatpak", "install", "-y", "--noninteractive", "flathub", "net.davidotek.pupgui2"]

def cmd_enable_cachyos_kernel() -> list[str]:
    return ["bash", "-c", f"set -e; {_dnf()} copr enable -y bieszczaders/kernel-cachyos; setsebool -P domain_kernel_load_modules 1; {_dnf()} install -y kernel-cachyos kernel-cachyos-devel-matched || {_dnf()} install -y kernel-cachyos"]

def cmd_install_nvidia_headers() -> list[str]:
    """One dnf transaction with the .run installer's build dependencies (no driver)."""
    return [_dnf(), "install", "-y", *NVIDIA_HEADER_PACKAGES]

def cmd_install_hyprland_stack() -> list[str]:
    return ["bash", "-c", f"set -e; {_dnf()} copr enable -y solopasha/hyprland; {_dnf()} install -y {' '.join(HYPRLAND_PACKAGES)}"]


# ---------------------------------------------------------------------- registry
@dataclass(slots=True, frozen=True)
class TweakState:
    active: bool
    available: bool = True  # False → prerequisites missing; button disabled
    note: str = ""  # shown under the description (prerequisite / warning)
    warning: str = ""  # shown in the confirmation dialog


@dataclass(slots=True, frozen=True)
class Tweak:
    id: str
    title: str
    description: str
    action_label: str
    command: Callable[[], list[str]]
    use_pkexec: bool
    probe: Callable[[], TweakState]
    scopes: tuple[str, ...] = field(default=("packages",))


@dataclass(slots=True, frozen=True)
class _Env:
    rpmfusion_free: bool
    rpmfusion_nonfree: bool
    flathub: bool


def _env() -> _Env:
    present = installed_rpms(("rpmfusion-free-release", "rpmfusion-nonfree-release"))
    flathub = False
    if shutil.which("flatpak"):
        out = runner.run(["flatpak", "remotes", "--columns=name"], timeout=10).stdout
        flathub = "flathub" in {ln.strip() for ln in out.splitlines()}
    return _Env("rpmfusion-free-release" in present, "rpmfusion-nonfree-release" in present,
                flathub)


def _probe_parallel() -> TweakState:
    return TweakState(active=is_dnf_fast_mirrors_enabled())


def _probe_codecs(env: _Env) -> TweakState:
    if is_rpm_installed("ffmpeg"):
        present = installed_rpm_specs(CODEC_CHECKED)
        missing = [p for p in CODEC_CHECKED if p not in present]
        # "Missing…" note turns the card's button into "Complete install"
        return TweakState(active=True, note=f"Missing: {', '.join(missing)}" if missing else "")
    if not env.rpmfusion_free:
        return TweakState(
            active=False,
            note="RPM Fusion Free will be enabled automatically.",
            warning="This first installs the RPM Fusion Free release package "
                    "(community repository) and imports its signing key.",
        )
    return TweakState(active=False)


def _probe_gaming(env: _Env) -> TweakState:
    present = installed_rpm_specs((*GAMING_PACKAGES, *GAMING_RUNTIME))
    missing_apps = [p for p in GAMING_PACKAGES if p not in present]
    missing_runtime = [p for p in GAMING_RUNTIME if p not in present]
    if not missing_apps:
        # Apps are there; anything runtime-related missing → card offers "Complete install".
        note = f"Missing: {', '.join(missing_runtime)}" if missing_runtime else ""
        blockers = [p for p in ("xrandr", "python3-certifi") if p in missing_runtime]
        if "lutris" in present and blockers:
            note += f" – Lutris won't start without {' and '.join(blockers)}."
        return TweakState(active=True, note=note)
    notes = []
    warning = ""
    if not (env.rpmfusion_free and env.rpmfusion_nonfree):
        notes.append("RPM Fusion Free + Nonfree (Steam) will be enabled automatically.")
        warning = ("This first installs the RPM Fusion Free and Nonfree release packages "
                   "(community repositories) and imports their signing keys.")
    if any(p in present for p in GAMING_PACKAGES):
        notes.append(f"Missing: {', '.join(missing_apps + missing_runtime)}")
    return TweakState(active=False, note=" ".join(notes), warning=warning)


def _probe_protonup(env: _Env) -> TweakState:
    if shutil.which("flatpak") is None:
        return TweakState(False, False, "Flatpak is not installed.")
    if is_flatpak_installed("net.davidotek.pupgui2"):
        return TweakState(active=True)
    if not env.flathub:
        return TweakState(False, False, "Requires the Flathub remote – add it in the Repos tab.")
    return TweakState(active=False)


def _probe_cachyos() -> TweakState:
    if is_rpm_installed("kernel-cachyos"):
        return TweakState(active=True, note="Select it as default in the Kernels tab.")
    if not cpu_supports_x86_64_v3():
        return TweakState(False, False,
                          "This CPU lacks x86-64-v3 (AVX2) – the CachyOS kernel won't boot.")
    secure_boot = get_secure_boot_state()
    if secure_boot:
        return TweakState(
            active=False,
            note="Secure Boot is enabled: the CachyOS kernel is unsigned and won't boot "
                 "unless you disable Secure Boot or enroll your own key.",
            warning="Secure Boot is ENABLED. The CachyOS kernel is not signed by Fedora, so "
                    "it will not boot until Secure Boot is disabled or a MOK is enrolled. "
                    "Your current kernel stays installed and remains the safe default.",
        )
    return TweakState(active=False)


def running_kernel_has_headers(release: str | None = None,
                               modules_root: Path = Path("/lib/modules")) -> bool:
    """The .run installer builds against /lib/modules/$(uname -r)/build."""
    return (modules_root / (release or platform.release()) / "build").exists()


def _probe_nvidia_headers() -> TweakState:
    present = installed_rpms(NVIDIA_KEY_PACKAGES)
    if "kernel-devel" not in present:
        return TweakState(active=False)
    notes: list[str] = []
    missing = [p for p in NVIDIA_KEY_PACKAGES if p not in present]
    if missing:
        notes.append(f"Missing: {', '.join(missing)}")
    if not running_kernel_has_headers():
        notes.append(f"No headers for the running kernel {platform.release()} – boot the "
                     "newest Fedora kernel (or install that kernel's -devel package) before "
                     "running the NVIDIA .run installer.")
    return TweakState(active=True, note=" ".join(notes))


def _probe_hyprland() -> TweakState:
    present = installed_rpms(HYPRLAND_PACKAGES)
    if "hyprland" in present:
        missing = [p for p in HYPRLAND_PACKAGES if p not in present]
        return TweakState(active=True, note=f"Missing extras: {', '.join(missing)}" if missing
                          else "")
    return TweakState(active=False)


def build_registry(env_factory: Callable[[], _Env] = _env) -> list[Tweak]:
    env_cache: list[_Env] = []

    def env() -> _Env:
        if not env_cache:
            env_cache.append(env_factory())
        return env_cache[0]

    return [
        Tweak("dnf-speed", "Faster DNF downloads",
              "Sets max_parallel_downloads=10 and fastestmirror=True in /etc/dnf/dnf.conf.",
              "Apply", cmd_set_dnf_parallel_downloads, True, _probe_parallel, ("repos",)),
        Tweak("codecs", "Full multimedia codecs",
              "Swaps Fedora's patent-free ffmpeg-free for RPM Fusion's full ffmpeg "
              "(H.264/HEVC/AAC playback and encoding), adds GStreamer plugins, PCM/WAV "
              "support (GStreamer base+good, SoX, libsndfile tools), obs-build and 32-bit "
              "(multilib) libraries.",
              "Install", cmd_install_multimedia_codecs, True, lambda: _probe_codecs(env()),
              ("packages", "repos")),
        Tweak("gaming", "Gaming Meta",
              "Steam, Lutris, GameMode, MangoHud, Gamescope, Protontricks and Wine, plus the "
              "runtime they need on Wayland: xrandr, XWayland, Vulkan and 32-bit Mesa. "
              f"Prefer a sandboxed Lutris? flatpak install flathub {LUTRIS_FLATPAK}",
              "Install", cmd_install_gaming_meta, True, lambda: _probe_gaming(env()),
              ("packages", "repos")),
        Tweak("protonup", "ProtonUp-Qt",
              "Install and update Proton-GE / Wine-GE builds for Steam and Lutris (Flatpak).",
              "Install", cmd_install_protonup_qt, False, lambda: _probe_protonup(env()),
              ("flatpak",)),
        Tweak("cachyos", "CachyOS kernel",
              "Performance-tuned kernel (BORE scheduler, x86-64-v3 build) from the "
              "bieszczaders/kernel-cachyos COPR. Your Fedora kernel stays installed.",
              "Install", cmd_enable_cachyos_kernel, True, _probe_cachyos,
              ("packages", "repos", "kernels")),
        Tweak("nvidia-headers", "Nvidia Headers",
              "Installs kernel headers and build dependencies required for the official "
              "NVIDIA .run driver (production branch). Does not install the driver itself "
              "and enables no NVIDIA repositories.",
              "Install Headers", cmd_install_nvidia_headers, True, _probe_nvidia_headers),
        Tweak("hyprland", "Hyprland desktop stack",
              "Hyprland compositor with Waybar, Wofi, SwayNC, screenshot tools and portals "
              "(solopasha/hyprland COPR). Pick it at the login screen afterwards.",
              "Install", cmd_install_hyprland_stack, True, _probe_hyprland,
              ("packages", "repos")),
    ]


def probe_all(registry: list[Tweak]) -> dict[str, TweakState]:
    states: dict[str, TweakState] = {}
    for tweak in registry:
        try:
            states[tweak.id] = tweak.probe()
        except Exception as exc:  # noqa: BLE001 – one broken probe must not hide the rest
            logger.exception("Probe %s failed", tweak.id)
            states[tweak.id] = TweakState(False, True, f"Could not detect state: {exc}")
    return states

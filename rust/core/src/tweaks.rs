//! One-click system tweaks (port of `syzygy.core.tweaks`): definitions, live state probes and the
//! commands they run. Everything privileged runs through pkexec; nothing here enables Terra
//! sub-repos or any NVIDIA repository, and the NVIDIA tweak never installs a driver.

use crate::cmd::{dnf_bin, run, which, Cmd};
use std::collections::HashSet;
use std::time::Duration;

pub const GAMING_PACKAGES: [&str; 7] = ["steam", "lutris", "gamemode", "mangohud", "gamescope", "protontricks", "wine"];
/// Host runtime the gaming RPMs expect but don't reliably pull in. Slim distros (Perihelion) ship
/// none of it, so it is probed: xrandr and python3-certifi (Lutris won't start without them),
/// pciutils/lspci, 7zip-standalone (7za), XWayland, Vulkan (64+32 bit) and Mesa, cabextract, unzip.
pub const GAMING_RUNTIME: [&str; 13] = [
    "xrandr", "python3-certifi", "pciutils", "7zip-standalone", "xorg-x11-server-Xwayland",
    "vulkan-tools", "vulkan-loader", "vulkan-loader.i686",
    "mesa-vulkan-drivers", "mesa-vulkan-drivers.i686", "mesa-dri-drivers.i686",
    "cabextract", "unzip",
];
pub const GAMING_OPTIONAL: [&str; 2] = ["gamemode.i686", "mangohud.i686"];
pub const CODEC_EXTRAS: [&str; 4] = ["gstreamer1-plugins-bad-freeworld", "gstreamer1-plugins-ugly", "gstreamer1-plugin-libav", "lame"];
pub const PCM_PACKAGES: [&str; 4] = ["gstreamer1-plugins-base", "gstreamer1-plugins-good", "sox", "libsndfile-utils"];
/// CMake/Ninja are deliberately absent: the Perihelion base image ships them.
pub const CODEC_TOOLING: [&str; 5] = ["obs-build", "glibc-devel.i686", "libgcc.i686", "libstdc++.i686", "libstdc++-devel.i686"];
pub const NVIDIA_HEADER_PACKAGES: [&str; 12] = ["kernel-devel", "kernel-headers", "gcc", "make", "dkms", "acpid", "libglvnd-glx", "libglvnd-opengl", "libglvnd-devel", "pkgconfig", "libxcb", "egl-wayland"];
pub const NVIDIA_KEY_PACKAGES: [&str; 5] = ["kernel-devel", "kernel-headers", "gcc", "make", "dkms"];
pub const PROTONUP_APP: &str = "net.davidotek.pupgui2";
/// Why Zoolander can't be installed: no Fedora-compatible source exists that we could confirm.
pub const ZOOLANDER_BLOCKER: &str = "Not available on Fedora yet: Zoolander is packaged only for PikaOS (Debian .deb via packages.pika-os.com). No COPR, Terra or Fedora repository for it was found, so Syzygy won't guess package names. This card unlocks when a Fedora repo ships it.";
const X86_64_V3: [&str; 8] = ["avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "movbe", "xsave"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Id { DnfSpeed, Codecs, Gaming, ProtonUp, CachyOs, NvidiaHeaders, Zoolander }

pub struct Tweak {
    pub id: Id,
    pub title: &'static str,
    pub description: &'static str,
    pub button: &'static str,
    /// Heads-up shown with the confirmation for tweaks that add third-party sources.
    pub extra_confirm: &'static str,
}

pub const TWEAKS: [Tweak; 7] = [
    Tweak { id: Id::DnfSpeed, title: "Faster DNF downloads", button: "Apply", extra_confirm: "",
        description: "Sets max_parallel_downloads=10 in /etc/dnf/dnf.conf (plus fastestmirror=True on classic dnf4, which dnf5 doesn't implement)." },
    Tweak { id: Id::Codecs, title: "Full multimedia codecs", button: "Install", extra_confirm: "",
        description: "Swaps Fedora's patent-free ffmpeg-free for RPM Fusion's full ffmpeg (H.264/HEVC/AAC), adds GStreamer plugins, PCM/WAV support (GStreamer base+good, SoX, libsndfile tools), obs-build and 32-bit (multilib) libraries." },
    Tweak { id: Id::Gaming, title: "Gaming Meta", button: "Install", extra_confirm: "",
        description: "Steam, Lutris, GameMode, MangoHud, Gamescope, Protontricks and Wine, plus the runtime they need on Wayland: xrandr, XWayland, Vulkan and 32-bit Mesa. Prefer a sandboxed Lutris? flatpak install flathub net.lutris.Lutris" },
    Tweak { id: Id::ProtonUp, title: "ProtonUp-Qt", button: "Install", extra_confirm: "",
        description: "Install and update Proton-GE / Wine-GE builds for Steam and Lutris (Flatpak)." },
    Tweak { id: Id::CachyOs, title: "CachyOS kernel", button: "Install", extra_confirm: "",
        description: "Performance-tuned kernel (BORE scheduler, x86-64-v3 build) from the bieszczaders/kernel-cachyos COPR. Your Fedora kernel stays installed." },
    Tweak { id: Id::NvidiaHeaders, title: "Nvidia Headers", button: "Install Headers", extra_confirm: "",
        description: "Installs kernel headers and build dependencies required for the official NVIDIA .run driver (production branch). Does not install the driver itself and enables no NVIDIA repositories." },
    Tweak { id: Id::Zoolander, title: "Zoolander desktop", button: "Install", extra_confirm: "",
        description: "PikaOS's lightweight Wayland compositor (Zoolander) with the fuzzel launcher. First version: core packages and fuzzel only, no bar or extras." },
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub active: bool,
    pub available: bool,
    /// Prerequisite / warning shown under the description. "Missing: …" turns Install into "Complete install".
    pub note: String,
    /// Extra line in the confirmation step.
    pub warning: String,
}

impl State {
    fn ok(active: bool) -> Self { Self { active, available: true, ..Default::default() } }
    fn note(active: bool, note: impl Into<String>) -> Self { Self { active, available: true, note: note.into(), warning: String::new() } }
    fn blocked(note: impl Into<String>) -> Self { Self { active: false, available: false, note: note.into(), warning: String::new() } }
    pub fn incomplete(&self) -> bool { self.active && self.note.starts_with("Missing") }
}

// ----------------------------------------------------------------------------- probes
fn rpm_ok(pkg: &str) -> bool { run(&["rpm", "-q", pkg], Duration::from_secs(8)).ok }

/// Installed names from one rpm call. Understands `name.arch` specs like `libgcc.i686`.
pub fn installed_specs(specs: &[&str]) -> HashSet<String> {
    let o = run(&[&["rpm", "-q", "--qf", "%{NAME}.%{ARCH}\n"][..], specs].concat(), Duration::from_secs(15));
    let seen: HashSet<&str> = o.stdout.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains(' ')).collect();
    let names: HashSet<&str> = seen.iter().filter_map(|s| s.rsplit_once('.').map(|(n, _)| n)).collect();
    let arch = [".i686", ".x86_64", ".noarch", ".aarch64"];
    specs.iter().filter(|s| if arch.iter().any(|a| s.ends_with(a)) { seen.contains(**s) } else { names.contains(**s) }).map(|s| s.to_string()).collect()
}

fn missing(specs: &[&str], present: &HashSet<String>) -> Vec<String> { specs.iter().filter(|s| !present.contains(**s)).map(|s| s.to_string()).collect() }

pub fn dnf_conf_state(text: &str) -> (bool, bool) {
    let get = |key: &str| text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_lowercase());
    let parallel = get("max_parallel_downloads").and_then(|v| v.parse::<u32>().ok()).is_some_and(|n| n >= 10);
    (parallel, get("fastestmirror").is_some_and(|v| matches!(v.as_str(), "true" | "1" | "yes")))
}

pub fn supports_x86_64_v3(cpuinfo: &str) -> bool {
    cpuinfo.lines().find(|l| l.starts_with("flags")).map(|l| {
        let flags: HashSet<&str> = l.split_once(':').map(|x| x.1).unwrap_or("").split_whitespace().collect();
        X86_64_V3.iter().all(|f| flags.contains(f)) && (flags.contains("abm") || flags.contains("lzcnt"))
    }).unwrap_or(false)
}

/// `Some(true)` when Secure Boot is on, `None` when it can't be told (BIOS, no efivars).
pub fn secure_boot() -> Option<bool> {
    let d = std::fs::read("/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c").ok()?;
    d.last().map(|b| *b == 1)
}

struct Env { rf_free: bool, rf_nonfree: bool, flathub: bool }

fn env() -> Env {
    let present = installed_specs(&["rpmfusion-free-release", "rpmfusion-nonfree-release"]);
    let flathub = which("flatpak") && run(&["flatpak", "remotes", "--columns=name"], Duration::from_secs(10)).stdout.lines().any(|l| l.trim() == "flathub");
    Env { rf_free: present.contains("rpmfusion-free-release"), rf_nonfree: present.contains("rpmfusion-nonfree-release"), flathub }
}

fn probe(id: Id, env: &Env) -> State {
    match id {
        Id::DnfSpeed => {
            let (parallel, fast) = dnf_conf_state(&std::fs::read_to_string("/etc/dnf/dnf.conf").unwrap_or_default());
            State::ok(parallel && (dnf_bin() == "dnf5" || fast))
        }
        Id::Codecs => {
            if rpm_ok("ffmpeg") {
                let checked: Vec<&str> = PCM_PACKAGES.iter().chain(CODEC_TOOLING.iter()).copied().collect();
                let miss = missing(&checked, &installed_specs(&checked));
                return if miss.is_empty() { State::ok(true) } else { State::note(true, format!("Missing: {}", miss.join(", "))) };
            }
            if !env.rf_free {
                return State { available: true, note: "RPM Fusion Free will be enabled automatically.".into(),
                    warning: "This first installs the RPM Fusion Free release package (community repository) and imports its signing key.".into(), ..Default::default() };
            }
            State::ok(false)
        }
        Id::Gaming => {
            let all: Vec<&str> = GAMING_PACKAGES.iter().chain(GAMING_RUNTIME.iter()).copied().collect();
            let present = installed_specs(&all);
            let miss_apps = missing(&GAMING_PACKAGES, &present);
            let miss_rt = missing(&GAMING_RUNTIME, &present);
            if miss_apps.is_empty() {
                let mut note = if miss_rt.is_empty() { String::new() } else { format!("Missing: {}", miss_rt.join(", ")) };
                let blockers: Vec<&str> = ["xrandr", "python3-certifi"].into_iter().filter(|p| miss_rt.iter().any(|m| m == p)).collect();
                if present.contains("lutris") && !blockers.is_empty() { note += &format!(" – Lutris won't start without {}.", blockers.join(" and ")); }
                return State::note(true, note);
            }
            let mut notes = vec![];
            let mut warning = String::new();
            if !(env.rf_free && env.rf_nonfree) {
                notes.push("RPM Fusion Free + Nonfree (Steam) will be enabled automatically.".to_string());
                warning = "This first installs the RPM Fusion Free and Nonfree release packages (community repositories) and imports their signing keys.".into();
            }
            if GAMING_PACKAGES.iter().any(|p| present.contains(*p)) { notes.push(format!("Missing: {}", [miss_apps, miss_rt].concat().join(", "))); }
            State { available: true, note: notes.join(" "), warning, ..Default::default() }
        }
        Id::ProtonUp => {
            if !which("flatpak") { return State::blocked("Flatpak is not installed."); }
            if run(&["flatpak", "info", PROTONUP_APP], Duration::from_secs(8)).ok { return State::ok(true); }
            if !env.flathub { return State::blocked("Requires the Flathub remote – add it in the Repos tab."); }
            State::ok(false)
        }
        Id::CachyOs => {
            if rpm_ok("kernel-cachyos") { return State::note(true, "Select it as default in the Kernels tab."); }
            if !supports_x86_64_v3(&std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default()) {
                return State::blocked("This CPU lacks x86-64-v3 (AVX2) – the CachyOS kernel won't boot.");
            }
            if secure_boot() == Some(true) {
                return State { available: true, active: false,
                    note: "Secure Boot is enabled: the CachyOS kernel is unsigned and won't boot unless you disable Secure Boot or enroll your own key.".into(),
                    warning: "Secure Boot is ENABLED. The CachyOS kernel is not signed by Fedora, so it will not boot until Secure Boot is disabled or a MOK is enrolled. Your current kernel stays installed and remains the safe default.".into() };
            }
            State::ok(false)
        }
        Id::NvidiaHeaders => {
            let present = installed_specs(&NVIDIA_KEY_PACKAGES);
            if !present.contains("kernel-devel") { return State::ok(false); }
            let mut notes = vec![];
            let miss = missing(&NVIDIA_KEY_PACKAGES, &present);
            if !miss.is_empty() { notes.push(format!("Missing: {}", miss.join(", "))); }
            let rel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string();
            if !std::path::Path::new(&format!("/lib/modules/{rel}/build")).exists() {
                notes.push(format!("No headers for the running kernel {rel} – boot the newest Fedora kernel (or install that kernel's -devel package) before running the NVIDIA .run installer."));
            }
            State::note(true, notes.join(" "))
        }
        Id::Zoolander => {
            if which("zoolander") || rpm_ok("zoolander") { return State::note(true, if which("fuzzel") { "" } else { "fuzzel launcher is not installed." }); }
            State::blocked(ZOOLANDER_BLOCKER)
        }
    }
}

pub fn probe_all() -> Vec<(Id, State)> {
    let e = env();
    TWEAKS.iter().map(|t| (t.id, probe(t.id, &e))).collect()
}

// ----------------------------------------------------------------------------- commands
fn skip_unavailable() -> &'static str { if dnf_bin() == "dnf5" { "--skip-unavailable" } else { "--setopt=strict=False" } }

/// Install RPM Fusion release packages only when missing. `$(rpm -E %fedora)` is evaluated on the
/// target (as RPM Fusion's own docs do), so spins with a custom VERSION_ID still work.
fn ensure_rpmfusion(nonfree: bool) -> String {
    let dnf = dnf_bin();
    let kinds: &[&str] = if nonfree { &["free", "nonfree"] } else { &["free"] };
    kinds.iter().map(|k| format!(
        "rpm -q rpmfusion-{k}-release >/dev/null 2>&1 || {{ echo 'Enabling RPM Fusion {k}…'; {dnf} install -y https://mirrors.rpmfusion.org/{k}/fedora/rpmfusion-{k}-release-$(rpm -E %fedora).noarch.rpm; }}\nrpm -q rpmfusion-{k}-release >/dev/null 2>&1 || {{ echo 'ERROR: rpmfusion-{k}-release did not install – the release URL for Fedora '$(rpm -E %fedora)' may not exist yet.' >&2; exit 1; }}"
    )).collect::<Vec<_>>().join("\n")
}

fn script(s: String) -> Cmd { Cmd::root(&["bash", "-c", &s]) }

pub fn command(id: Id) -> Cmd {
    let dnf = dnf_bin();
    match id {
        Id::DnfSpeed => {
            let mut s = String::from("set -e\nCONF=/etc/dnf/dnf.conf\n");
            let opts: &[(&str, &str)] = if dnf == "dnf5" { &[("max_parallel_downloads", "10")] } else { &[("max_parallel_downloads", "10"), ("fastestmirror", "True")] };
            for (k, v) in opts {
                s += &format!("if grep -q '^{k}=' \"$CONF\" 2>/dev/null; then sed -i 's/^{k}=.*/{k}={v}/' \"$CONF\"; else echo '{k}={v}' >> \"$CONF\"; fi\n");
            }
            s += "echo \"Updated $CONF:\"; grep -E '^(max_parallel_downloads|fastestmirror)=' \"$CONF\"";
            script(s)
        }
        Id::Codecs => {
            let tail: Vec<&str> = CODEC_EXTRAS.iter().chain(PCM_PACKAGES.iter()).chain(CODEC_TOOLING.iter()).copied().collect();
            script(format!("set -e\n{rf}\nif rpm -q ffmpeg-free >/dev/null 2>&1; then\n    {dnf} swap -y ffmpeg-free ffmpeg --allowerasing\nelse\n    {dnf} install -y ffmpeg --allowerasing\nfi\n{dnf} upgrade -y @multimedia --setopt=install_weak_deps=False --exclude=PackageKit-gstreamer-plugin || echo \"(multimedia group update skipped)\"\n{dnf} install -y {skip} {pk}",
                rf = ensure_rpmfusion(false), skip = skip_unavailable(), pk = tail.join(" ")))
        }
        Id::Gaming => {
            let pk: Vec<&str> = GAMING_PACKAGES.iter().chain(GAMING_RUNTIME.iter()).chain(GAMING_OPTIONAL.iter()).copied().collect();
            script(format!("set -e\n{rf}\n{dnf} install -y {skip} {pk}\nif command -v xrandr >/dev/null 2>&1; then echo \"xrandr present – Lutris display detection OK\"; else echo \"WARNING: xrandr is still missing – Lutris may fail to start.\" >&2; fi\nif python3 -c \"import certifi\" >/dev/null 2>&1; then echo \"python3-certifi present – Lutris can import it\"; else echo \"WARNING: python3 'certifi' is still missing – Lutris will not start.\" >&2; fi",
                rf = ensure_rpmfusion(true), skip = skip_unavailable(), pk = pk.join(" ")))
        }
        Id::ProtonUp => Cmd::flatpak(&["install", "-y", "--noninteractive", "flathub", PROTONUP_APP]),
        Id::CachyOs => script(format!("set -e; {dnf} copr enable -y bieszczaders/kernel-cachyos; setsebool -P domain_kernel_load_modules 1; {dnf} install -y kernel-cachyos kernel-cachyos-devel-matched || {dnf} install -y kernel-cachyos")),
        Id::NvidiaHeaders => { let mut a = vec![dnf, "install", "-y"]; a.extend(NVIDIA_HEADER_PACKAGES); Cmd::root(&a) }
        // Unreachable while the probe marks Zoolander unavailable; harmless if ever invoked.
        Id::Zoolander => Cmd::user(&["echo", "Zoolander has no Fedora package source yet."]),
    }
}

pub fn tweak(id: Id) -> &'static Tweak { TWEAKS.iter().find(|t| t.id == id).expect("registered") }

#[cfg(test)]
mod tests {
    use super::*;

    fn text(c: &Cmd) -> String { c.argv.join(" ") }

    #[test]
    fn every_privileged_tweak_uses_pkexec_and_flatpak_does_not() {
        for t in &TWEAKS {
            let c = command(t.id);
            if t.id == Id::Zoolander { continue; }
            assert_eq!(c.pkexec, t.id != Id::ProtonUp, "{:?}", t.id);
        }
    }

    #[test]
    fn nvidia_headers_installs_no_driver_and_no_nvidia_repo() {
        let s = text(&command(Id::NvidiaHeaders));
        assert!(s.contains("kernel-devel") && s.contains("dkms"));
        for bad in ["akmod", "xorg-x11-drv-nvidia", "nvidia-driver", "copr", "rpmfusion", "config-manager"] { assert!(!s.contains(bad), "{bad}"); }
    }

    #[test]
    fn nothing_enables_terra_subrepos_or_nvidia_repos() {
        for t in &TWEAKS { let s = text(&command(t.id)); for bad in ["terra-", "negativo17", "nvidia-driver", "cuda"] { assert!(!s.contains(bad), "{:?} {bad}", t.id); } }
    }

    #[test]
    fn gaming_meta_carries_the_lutris_runtime_deps() {
        let s = text(&command(Id::Gaming));
        for p in ["xrandr", "python3-certifi", "pciutils", "7zip-standalone", "vulkan-tools", "xorg-x11-server-Xwayland"] { assert!(s.contains(p), "{p}"); }
        assert!(s.contains("--skip-unavailable") || s.contains("strict=False"));
        assert!(!s.contains(" 7zip "), "plain 7zip doesn't ship 7za");
        assert!(s.contains("rpmfusion-nonfree-release") && s.contains("$(rpm -E %fedora)"));
    }

    #[test]
    fn codecs_keep_cmake_and_ninja_out_and_swap_ffmpeg() {
        let s = text(&command(Id::Codecs));
        assert!(!s.contains("cmake") && !s.contains("ninja"));
        assert!(s.contains("swap -y ffmpeg-free ffmpeg --allowerasing") && s.contains("obs-build") && s.contains("libgcc.i686"));
        assert!(s.contains("rpmfusion-free-release") && !s.contains("rpmfusion-nonfree"));
    }

    #[test]
    fn dnf_speed_probe_and_script() {
        assert_eq!(dnf_conf_state("[main]\nmax_parallel_downloads=10\nfastestmirror=True\n"), (true, true));
        assert_eq!(dnf_conf_state("[main]\nmax_parallel_downloads=3\n"), (false, false));
        assert_eq!(dnf_conf_state("[main]\n"), (false, false));
        let s = text(&command(Id::DnfSpeed));
        assert!(s.contains("max_parallel_downloads"));
        if dnf_bin() == "dnf5" { assert!(!s.contains("fastestmirror=True'"), "dnf5 doesn't implement fastestmirror"); }
    }

    #[test]
    fn zoolander_is_blocked_with_a_reason_and_never_privileged() {
        assert!(ZOOLANDER_BLOCKER.contains("PikaOS") && ZOOLANDER_BLOCKER.contains("won't guess"));
        assert!(!command(Id::Zoolander).pkexec);
        assert!(TWEAKS.iter().all(|t| t.title != "Hyprland desktop stack"));
    }

    #[test]
    fn rpmfusion_release_urls_follow_the_official_pattern_and_fail_loudly() {
        let s = text(&command(Id::Gaming));
        assert!(s.contains("https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm"));
        assert!(s.contains("https://mirrors.rpmfusion.org/nonfree/fedora/rpmfusion-nonfree-release-$(rpm -E %fedora).noarch.rpm"));
        assert!(s.contains("did not install"), "a bad URL must stop with a clear error");
    }

    #[test]
    fn cpu_flag_detection() {
        let ok = "flags\t\t: fpu avx avx2 bmi1 bmi2 f16c fma movbe xsave abm sse4_2\n";
        assert!(supports_x86_64_v3(ok));
        assert!(!supports_x86_64_v3("flags\t\t: fpu avx sse4_2\n"));
        assert!(!supports_x86_64_v3("model name : x\n"));
    }

    #[test]
    fn incomplete_installs_are_detected() {
        assert!(State::note(true, "Missing: xrandr").incomplete());
        assert!(!State::note(true, "Select it as default").incomplete());
        assert!(!State::note(false, "Missing: x").incomplete());
    }
}

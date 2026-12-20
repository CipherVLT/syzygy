//! Combined RPM + Flatpak update list with reboot hints (port of `syzygy.core.updates`).

use crate::cmd::{dnf_bin, run, run_with_env, Cmd};
use crate::glob::fnmatch;
use std::time::Duration;

const REBOOT_PATTERNS: [&str; 14] = [
    "kernel*", "glibc*", "systemd*", "linux-firmware*", "*-firmware", "dbus*", "mesa-*",
    "nvidia*", "akmod-nvidia*", "grub2-*", "shim-*", "dracut*", "NetworkManager*", "polkit*",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Rpm, Flatpak }

/// What the transaction would do with a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Upgrade,
    /// Installed because an upgrade needs it (e.g. a new `kernel-cachyos` for `…-devel-matched`).
    Install,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateItem {
    pub change: Change,
    pub kind: Kind,
    pub name: String,
    pub new_version: String,
    pub repo: String,
    /// Flatpak ref id / branch; empty for RPMs.
    pub app_id: String,
    pub installation: String,
    pub old_version: Option<String>,
    pub size: u64,
    pub summary: String,
}

impl UpdateItem {
    pub fn key(&self) -> String {
        match self.kind { Kind::Rpm => format!("rpm:{}", self.name), Kind::Flatpak => format!("flatpak:{}@{}", self.app_id, self.installation) }
    }
    pub fn needs_reboot(&self) -> bool {
        self.kind == Kind::Rpm && REBOOT_PATTERNS.iter().any(|p| fnmatch(p, &self.name))
    }
}

/// `dnf check-update` prints `name.arch  version  repo` rows after a blank line.
pub fn parse_check_update(output: &str) -> Vec<UpdateItem> {
    let mut items = vec![];
    for line in output.lines() {
        if line.starts_with(char::is_whitespace) { continue; }
        if line.starts_with("Obsoleting") { break; }
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() != 3 || !f[0].contains('.') { continue; }
        if f[0].starts_with("Last") || f[0].starts_with("Updating") { continue; }
        let name = f[0].rsplit_once('.').map_or(f[0], |(n, _arch)| n);
        items.push(UpdateItem { kind: Kind::Rpm, name: name.into(), new_version: f[1].into(), repo: f[2].into(), app_id: String::new(), installation: String::new(), old_version: None, size: 0, summary: String::new(), change: Change::Upgrade });
    }
    items
}

pub fn check_rpm(refresh: bool) -> Result<Vec<UpdateItem>, String> {
    let mut argv = vec![dnf_bin(), "check-update"];
    if refresh { argv.push("--refresh"); }
    let o = run(&argv, Duration::from_secs(180));
    if let Some(e) = o.error { return Err(e); }
    if o.timed_out { return Err("Checking for updates timed out".into()); }
    match o.code {
        Some(100) => Ok(parse_check_update(&o.stdout)),
        Some(0) => Ok(vec![]),
        c => Err(format!("{} check-update failed ({}): {}", dnf_bin(), c.map_or("signal".into(), |c| c.to_string()), o.stderr.lines().last().unwrap_or("").trim())),
    }
}

pub fn check_flatpak() -> Vec<UpdateItem> {
    let mut items = vec![];
    for scope in ["system", "user"] {
        let o = run(&["flatpak", "remote-ls", "--updates", &format!("--{scope}"), "--columns=name,application,version,branch,origin"], Duration::from_secs(60));
        for line in o.stdout.lines().filter(|l| !l.trim().is_empty()) {
            let p: Vec<&str> = line.split('\t').map(str::trim).collect();
            if p.len() < 2 { continue; }
            items.push(UpdateItem {
                kind: Kind::Flatpak, name: p[0].into(), new_version: p.get(2).copied().unwrap_or("").into(),
                repo: p.get(4).copied().unwrap_or("").into(), app_id: p[1].into(), installation: scope.into(), old_version: None, size: 0, summary: String::new(), change: Change::Upgrade,
            });
        }
    }
    items
}

#[cfg(feature = "dnf5daemon")]
impl From<crate::dnf5d::Upgrade> for UpdateItem {
    fn from(u: crate::dnf5d::Upgrade) -> Self {
        UpdateItem { kind: Kind::Rpm, name: u.name, new_version: u.new_evr, repo: u.repo, app_id: String::new(),
                     installation: String::new(), old_version: u.old_evr, size: u.download_size, summary: u.summary, change: Change::Upgrade }
    }
}

// ---------------------------------------------------------------- transaction preview
const ARCHES: [&str; 6] = ["x86_64", "noarch", "i686", "aarch64", "src", "x86_64_v3"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub items: Vec<UpdateItem>,
    /// `Transaction Summary` counts exactly as dnf prints them, e.g. ("Installing", 4).
    pub summary: Vec<(String, u32)>,
    pub nothing_to_do: bool,
    /// True when dnf printed a transaction (or "Nothing to do"), i.e. the output was understood.
    pub understood: bool,
    pub raw: String,
}

fn strip_epoch(v: &str) -> &str { v.strip_prefix("0:").unwrap_or(v) }

/// Parse `dnf5 upgrade --assumeno` output: the same package tables you see in a terminal.
/// Rows are matched by `name  arch  version` so wrapped cells and the indented
/// `replacing …` lines can't confuse it.
pub fn parse_preview(output: &str) -> Preview {
    #[derive(Clone, Copy, PartialEq)]
    enum Sec { None, Upgrade, Install, Remove, Summary, Other }
    let mut p = Preview { raw: output.to_string(), ..Default::default() };
    let mut sec = Sec::None;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; }
        if trimmed == "Nothing to do." || trimmed.starts_with("Nothing to do") { p.nothing_to_do = true; p.understood = true; }
        if !line.starts_with(char::is_whitespace) && trimmed.ends_with(':') {
            let h = trimmed.trim_end_matches(':').to_lowercase();
            sec = match h.as_str() {
                "upgrading" => Sec::Upgrade,
                h if h.starts_with("installing") => Sec::Install,
                h if h.starts_with("removing") => Sec::Remove,
                "transaction summary" => { p.understood = true; Sec::Summary }
                _ => Sec::Other,
            };
            continue;
        }
        if sec == Sec::Summary {
            if let Some((label, rest)) = trimmed.split_once(':') {
                if let Some(n) = rest.split_whitespace().next().and_then(|n| n.parse::<u32>().ok()) {
                    p.summary.push((label.trim().to_string(), n));
                }
            }
            continue;
        }
        if matches!(sec, Sec::None | Sec::Other | Sec::Summary) { continue; }
        let f: Vec<&str> = trimmed.split_whitespace().collect();
        if f.first() == Some(&"replacing") {
            // "  replacing mangowm  x86_64  0:0.19.18-1.fc45  terra  878.4 KiB"
            if f.len() >= 4 && ARCHES.contains(&f[2]) {
                if let Some(last) = p.items.iter_mut().rev().find(|i| i.name == f[1]) {
                    last.old_version = Some(strip_epoch(f[3]).to_string());
                }
            }
            continue;
        }
        if f.len() < 3 || !ARCHES.contains(&f[1]) { continue; } // header row or a wrapped cell
        let size = if f.len() >= 6 { crate::flatpak::parse_size(&format!("{} {}", f[4], f[5])) } else { 0 };
        p.items.push(UpdateItem {
            kind: Kind::Rpm, name: f[0].into(), new_version: strip_epoch(f[2]).into(), repo: f.get(3).copied().unwrap_or("").into(),
            app_id: String::new(), installation: String::new(), old_version: None, size, summary: String::new(),
            change: match sec { Sec::Upgrade => Change::Upgrade, Sec::Install => Change::Install, _ => Change::Remove },
        });
    }
    p
}

/// Ask dnf what `dnf upgrade --refresh` would do – always refreshing metadata first, over every
/// enabled repo – without touching the system (`--assumeno`; dnf exits 1 on purpose, so success
/// is judged by the output, not the exit code).
pub fn preview_rpm() -> Result<Preview, String> {
    let bin = dnf_bin();
    let o = run_with_env(&[bin, "upgrade", "--assumeno", "--refresh"], Duration::from_secs(300), &[("LC_ALL", "C"), ("LANG", "C"), ("COLUMNS", "300")]);
    if let Some(e) = o.error { return Err(e); }
    if o.timed_out { return Err("Refreshing repository metadata timed out (5 min)".into()); }
    let mut p = parse_preview(&format!("{}\n{}", o.stdout, o.stderr));
    if !p.understood {
        let tail = o.stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("no output").trim().to_string();
        return Err(format!("{bin} upgrade --refresh failed: {tail}"));
    }
    p.raw = o.stdout;
    Ok(p)
}

/// Everything available now: the refreshed dnf transaction preview plus Flatpak updates.
/// Returns the items, the preview (for the summary / raw output) and an RPM-side error.
pub fn check_all() -> (Vec<UpdateItem>, Option<Preview>, Option<String>) {
    let (mut items, preview, err) = match preview_rpm() {
        Ok(p) => (p.items.clone(), Some(p), None),
        Err(e) => (vec![], None, Some(e)),
    };
    items.extend(check_flatpak());
    (items, preview, err)
}

/// One command per kind: RPMs go through pkexec, Flatpaks never do.
pub fn commands(selected: &[UpdateItem], all: bool) -> Vec<Cmd> {
    // Only real upgrades are named; packages dnf pulls in (new kernels, dependencies) follow on their own.
    let rpms: Vec<String> = selected.iter().filter(|i| i.kind == Kind::Rpm && i.change == Change::Upgrade).map(|i| i.name.clone()).collect();
    let fps: Vec<String> = selected.iter().filter(|i| i.kind == Kind::Flatpak).map(|i| i.app_id.clone()).collect();
    let mut out = vec![];
    if !rpms.is_empty() { out.push(Cmd::rpm(&["upgrade", "-y", "--refresh"]).with(if all { vec![] } else { rpms })); }
    if !fps.is_empty() { out.push(Cmd::flatpak(&["update", "-y", "--noninteractive"]).with(if all { vec![] } else { fps })); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_check_update() {
        let out = "Last metadata expiration check\n\nkernel-core.x86_64  6.20.2-1.fc45  updates\nhtop.x86_64 3.4-1.fc45 fedora\n  continuation line\nObsoleting packages\nold.x86_64 1 x\n";
        let u = parse_check_update(out);
        assert_eq!(u.len(), 2);
        assert!(u[0].needs_reboot() && !u[1].needs_reboot());
        assert_eq!((u[1].name.as_str(), u[1].repo.as_str()), ("htop", "fedora"));
    }

    const USER_OUTPUT: &str = "RPM Fusion for Fedora 45 - Nonfree - Updates                 100% |   6.2 KiB/s |   5.8 KiB |  00m00s
Repositories loaded.
Package                      Arch   Version                    Repository       Size
Upgrading:
 kernel-cachyos-devel-matched x86_64 0:7.3.10-1.cachyos1.fc45 copr:copr.fedor   0.0 B
B
  replacing kernel-cachyos-devel-matched x86_64 0:7.3.9-1.cachyos1.fc45 copr:copr.fedor   0.0 B
 mangowm                      x86_64 0:0.19.19-1.fc45        terra          878.4 KiB
iB
  replacing mangowm           x86_64 0:0.19.18-1.fc45        terra          878.4 KiB
Installing:
 kernel-cachyos               x86_64 0:7.3.10-1.cachyos1.fc45 copr:copr.fedor   0.0 B
B
Installing dependencies:
 kernel-cachyos-core          x86_64 0:7.3.10-1.cachyos1.fc45 copr:copr.fedor 119.0 MiB
iB
 kernel-cachyos-devel         x86_64 0:7.3.10-1.cachyos1.fc45 copr:copr.fedor  89.3 MiB
ls

Transaction Summary:
 Installing:         4 packages
 Upgrading:          2 packages
 Replacing:          2 packages

Total size of inbound packages is 174 MiB. Need to download 174 MiB.
Operation aborted by the user.
";

    #[test]
    fn preview_matches_what_the_terminal_shows() {
        let p = parse_preview(USER_OUTPUT);
        assert!(p.understood && !p.nothing_to_do);
        let by = |n: &str| p.items.iter().find(|i| i.name == n).unwrap_or_else(|| panic!("{n} missing"));
        assert_eq!(p.items.len(), 5, "{:?}", p.items.iter().map(|i| &i.name).collect::<Vec<_>>());
        assert_eq!(by("mangowm").change, Change::Upgrade);
        assert_eq!(by("mangowm").old_version.as_deref(), Some("0.19.18-1.fc45"));
        assert_eq!(by("mangowm").new_version, "0.19.19-1.fc45");
        assert_eq!(by("kernel-cachyos-devel-matched").old_version.as_deref(), Some("7.3.9-1.cachyos1.fc45"));
        assert_eq!(by("kernel-cachyos").change, Change::Install);
        assert_eq!(by("kernel-cachyos-core").change, Change::Install);
        assert_eq!(by("kernel-cachyos-core").size, 119 * 1024 * 1024);
        assert_eq!(p.summary, [("Installing".to_string(), 4), ("Upgrading".to_string(), 2), ("Replacing".to_string(), 2)]);
    }

    #[test]
    fn preview_nothing_to_do_and_garbage() {
        let p = parse_preview("Repositories loaded.\nNothing to do.\n");
        assert!(p.understood && p.nothing_to_do && p.items.is_empty());
        assert!(!parse_preview("Failed to resolve the transaction\n").understood);
        let r = parse_preview("Removing:\n foo x86_64 1-1.fc45 @System 1.0 MiB\nTransaction Summary:\n Removing: 1 packages\n");
        assert_eq!(r.items[0].change, Change::Remove);
    }

    #[test]
    fn selected_updates_name_only_upgrades_and_refresh_first() {
        let p = parse_preview(USER_OUTPUT);
        let c = commands(&p.items, false);
        assert!(c[0].argv.contains(&"--refresh".to_string()));
        assert!(c[0].argv.contains(&"mangowm".to_string()) && !c[0].argv.contains(&"kernel-cachyos".to_string()));
        assert!(commands(&p.items, true)[0].argv.ends_with(&["--refresh".to_string()]));
    }

    #[test]
    fn commands_split_by_kind_and_pkexec() {
        let r = UpdateItem { kind: Kind::Rpm, name: "htop".into(), new_version: "1".into(), repo: "f".into(), app_id: String::new(), installation: String::new(), old_version: None, size: 0, summary: String::new(), change: Change::Upgrade };
        let f = UpdateItem { kind: Kind::Flatpak, name: "Firefox".into(), new_version: "1".into(), repo: "flathub".into(), app_id: "org.mozilla.firefox".into(), installation: "system".into(), old_version: None, size: 0, summary: String::new(), change: Change::Upgrade };
        let c = commands(&[r.clone(), f.clone()], false);
        assert_eq!(c.len(), 2);
        assert!(c[0].pkexec && c[0].argv.contains(&"htop".to_string()));
        assert!(!c[1].pkexec && c[1].argv.contains(&"org.mozilla.firefox".to_string()));
        let all = commands(&[r], true);
        assert_eq!(all.len(), 1);
        assert!(!all[0].argv.contains(&"htop".to_string()));
        assert!(commands(&[], true).is_empty());
    }
}

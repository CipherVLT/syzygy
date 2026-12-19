//! Combined RPM + Flatpak update list with reboot hints (port of `syzygy.core.updates`).

use crate::cmd::{dnf_bin, run, Cmd};
use crate::glob::fnmatch;
use std::time::Duration;

const REBOOT_PATTERNS: [&str; 14] = [
    "kernel*", "glibc*", "systemd*", "linux-firmware*", "*-firmware", "dbus*", "mesa-*",
    "nvidia*", "akmod-nvidia*", "grub2-*", "shim-*", "dracut*", "NetworkManager*", "polkit*",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Rpm, Flatpak }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateItem {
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
        items.push(UpdateItem { kind: Kind::Rpm, name: name.into(), new_version: f[1].into(), repo: f[2].into(), app_id: String::new(), installation: String::new(), old_version: None, size: 0, summary: String::new() });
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
                repo: p.get(4).copied().unwrap_or("").into(), app_id: p[1].into(), installation: scope.into(), old_version: None, size: 0, summary: String::new(),
            });
        }
    }
    items
}

#[cfg(feature = "dnf5daemon")]
impl From<crate::dnf5d::Upgrade> for UpdateItem {
    fn from(u: crate::dnf5d::Upgrade) -> Self {
        UpdateItem { kind: Kind::Rpm, name: u.name, new_version: u.new_evr, repo: u.repo, app_id: String::new(),
                     installation: String::new(), old_version: u.old_evr, size: u.download_size, summary: u.summary }
    }
}

/// RPM updates via the dnf5 daemon (read-only, has old versions and sizes); falls back to
/// `dnf check-update`. Flatpak updates are appended. The error covers the RPM side only.
pub fn check_all() -> (Vec<UpdateItem>, Option<String>) {
    #[cfg(feature = "dnf5daemon")]
    let daemon = crate::dnf5d::list_upgrades().ok().map(|u| u.into_iter().map(UpdateItem::from).collect::<Vec<_>>());
    #[cfg(not(feature = "dnf5daemon"))]
    let daemon: Option<Vec<UpdateItem>> = None;
    let (mut items, err) = match daemon {
        Some(v) => (v, None),
        None => match check_rpm(false) { Ok(v) => (v, None), Err(e) => (vec![], Some(e)) },
    };
    items.extend(check_flatpak());
    (items, err)
}

/// One command per kind: RPMs go through pkexec, Flatpaks never do.
pub fn commands(selected: &[UpdateItem], all: bool) -> Vec<Cmd> {
    let rpms: Vec<String> = selected.iter().filter(|i| i.kind == Kind::Rpm).map(|i| i.name.clone()).collect();
    let fps: Vec<String> = selected.iter().filter(|i| i.kind == Kind::Flatpak).map(|i| i.app_id.clone()).collect();
    let mut out = vec![];
    if !rpms.is_empty() { out.push(Cmd::rpm(&["upgrade", "-y"]).with(if all { vec![] } else { rpms })); }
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

    #[test]
    fn commands_split_by_kind_and_pkexec() {
        let r = UpdateItem { kind: Kind::Rpm, name: "htop".into(), new_version: "1".into(), repo: "f".into(), app_id: String::new(), installation: String::new(), old_version: None, size: 0, summary: String::new() };
        let f = UpdateItem { kind: Kind::Flatpak, name: "Firefox".into(), new_version: "1".into(), repo: "flathub".into(), app_id: "org.mozilla.firefox".into(), installation: "system".into(), old_version: None, size: 0, summary: String::new() };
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

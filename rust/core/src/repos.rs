//! Repositories: listing, enable/disable, COPR, RPM Fusion, Flathub (port of `syzygy.core.repos`).
//! Terra is just another repo here; its sub-repos (mesa, nvidia, extras, multimedia) replace
//! system packages, so Syzygy will disable them on request but never enables them.

use crate::cmd::{dnf_bin, run_with_env, Cmd};
use crate::terra::is_terra_repo;
use std::time::Duration;

pub const FLATHUB_URL: &str = "https://dl.flathub.org/repo/flathub.flatpakrepo";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Fedora, RpmFusion, Terra, Copr, ThirdParty }

impl Kind {
    pub fn label(self) -> &'static str {
        match self { Kind::Fedora => "Fedora", Kind::RpmFusion => "RPM Fusion", Kind::Terra => "Terra", Kind::Copr => "COPR", Kind::ThirdParty => "Third-party" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo { pub id: String, pub name: String, pub enabled: bool }

impl Repo {
    pub fn kind(&self) -> Kind { kind_of(&self.id) }
    pub fn copr_slug(&self) -> Option<String> { copr_slug_from_id(&self.id) }
}

pub fn kind_of(id: &str) -> Kind {
    let l = id.to_lowercase();
    if l.starts_with("copr:") || l.starts_with("_copr") { Kind::Copr }
    else if is_terra_repo(&l) { Kind::Terra }
    else if l.starts_with("rpmfusion") { Kind::RpmFusion }
    else if l == "fedora" || l.starts_with("fedora-") || l.starts_with("updates") || l.starts_with("fedora") { Kind::Fedora }
    else { Kind::ThirdParty }
}

/// Terra sub-repos that swap out core system packages (Mesa, NVIDIA, …).
pub fn is_terra_replacement(id: &str) -> bool {
    is_terra_repo(id) && id.trim_start_matches('@') != "terra" && !id.ends_with("-source") && !id.ends_with("-debuginfo")
}

/// Whether the UI may offer "Enable" for this repo.
pub fn can_enable(id: &str) -> bool { !is_terra_replacement(id) }

/// `copr:copr.fedorainfracloud.org:group_kde:stable` → `@kde/stable`.
pub fn copr_slug_from_id(id: &str) -> Option<String> {
    let parts: Vec<&str> = id.split(':').collect();
    if parts.len() < 4 || parts[0] != "copr" { return None; }
    let owner = match parts[2].strip_prefix("group_") { Some(g) => format!("@{g}"), None => parts[2].to_string() };
    Some(format!("{owner}/{}", parts[3..].join(":")))
}

pub fn is_valid_copr_slug(s: &str) -> bool {
    let s = s.trim();
    let Some((owner, project)) = s.split_once('/') else { return false };
    let ok = |t: &str, extra: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c) || extra.contains(c));
    ok(owner.strip_prefix('@').unwrap_or(owner), "") && ok(project, "+") && !project.contains('/')
}

/// Rows of `dnf repolist --all`: `id  name  status` separated by runs of spaces.
pub fn parse_repolist(out: &str) -> Vec<Repo> {
    let mut repos = Vec::new();
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() || t.to_lowercase().starts_with("repo id") { continue; }
        let id = t.split_whitespace().next().unwrap_or("");
        let status = t.split_whitespace().last().unwrap_or("").to_lowercase();
        if status != "enabled" && status != "disabled" { continue; }
        let name = t[id.len()..t.rfind(char::is_whitespace).unwrap_or(t.len())].trim().to_string();
        repos.push(Repo { id: id.to_string(), name: if name.is_empty() { id.to_string() } else { name }, enabled: status == "enabled" });
    }
    repos.sort_by(|a, b| (!a.enabled, a.id.to_lowercase()).cmp(&(!b.enabled, b.id.to_lowercase())));
    repos.dedup_by(|a, b| a.id == b.id);
    repos
}

pub fn list_repositories() -> Vec<Repo> {
    let o = run_with_env(&[dnf_bin(), "repolist", "--all"], Duration::from_secs(40), &[("LC_ALL", "C"), ("COLUMNS", "300")]);
    parse_repolist(&o.stdout)
}

// ----------------------------------------------------------------------------- quick setups
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FlathubState { #[default] Missing, Disabled, Filtered, Enabled }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup { pub rpmfusion_free: bool, pub rpmfusion_nonfree: bool, pub flathub: FlathubState, pub has_flatpak: bool, pub has_copr: bool }

pub fn parse_flathub(out: &str) -> FlathubState {
    for line in out.lines() {
        let mut p = line.split('\t');
        if p.next().map(str::trim) == Some("flathub") {
            let o = p.next().unwrap_or("").to_lowercase();
            return if o.contains("disabled") { FlathubState::Disabled } else if o.contains("filtered") { FlathubState::Filtered } else { FlathubState::Enabled };
        }
    }
    FlathubState::Missing
}

fn rpm_installed(name: &str) -> bool { crate::cmd::run(&["rpm", "-q", name], Duration::from_secs(10)).ok }

pub fn get_setup() -> Setup {
    let has_flatpak = crate::cmd::which("flatpak");
    let flathub = if has_flatpak {
        parse_flathub(&crate::cmd::run(&["flatpak", "remotes", "--show-disabled", "--columns=name,options"], Duration::from_secs(15)).stdout)
    } else { FlathubState::Missing };
    Setup { rpmfusion_free: rpm_installed("rpmfusion-free-release"), rpmfusion_nonfree: rpm_installed("rpmfusion-nonfree-release"), flathub, has_flatpak, has_copr: copr_plugin_installed() }
}

/// `dnf copr` ships in dnf5-plugins (dnf5) or dnf-plugins-core (dnf4).
pub fn copr_plugin_package() -> &'static str { if dnf_bin() == "dnf5" { "dnf5-plugins" } else { "dnf-plugins-core" } }
pub fn copr_plugin_installed() -> bool { rpm_installed(copr_plugin_package()) }
pub fn cmd_install_copr_plugin() -> Cmd { Cmd::rpm(&["install", "-y", copr_plugin_package()]) }

pub fn fedora_version() -> String {
    let o = crate::cmd::run(&["rpm", "-E", "%fedora"], Duration::from_secs(5));
    let v = o.stdout.trim();
    if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) { v.to_string() } else { "45".into() }
}

// ----------------------------------------------------------------------------- commands
pub fn cmd_set_enabled(id: &str, on: bool) -> Cmd {
    if dnf_bin() == "dnf5" {
        Cmd::rpm(&["config-manager", "setopt", &format!("{id}.enabled={}", on as u8)])
    } else {
        Cmd::rpm(&["config-manager", if on { "--set-enabled" } else { "--set-disabled" }, id])
    }
}

/// Shows which RPM Fusion repos ended up enabled, so a bad or half-applied install is visible.
pub fn cmd_rpmfusion_verify() -> Cmd { Cmd::user(&[dnf_bin(), "repolist", "--enabled", "rpmfusion*"]) }

pub fn cmd_rpmfusion(free: bool, nonfree: bool, ver: &str) -> Cmd {
    let mut a = vec!["install".to_string(), "-y".into()];
    if free { a.push(format!("https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-{ver}.noarch.rpm")); }
    if nonfree { a.push(format!("https://mirrors.rpmfusion.org/nonfree/fedora/rpmfusion-nonfree-release-{ver}.noarch.rpm")); }
    let refs: Vec<&str> = a.iter().map(String::as_str).collect();
    Cmd::rpm(&refs)
}

/// Flatpak remotes are system-wide and polkit-gated by Flatpak itself: no pkexec.
pub fn cmds_flathub() -> Vec<Cmd> {
    vec![
        Cmd::flatpak(&["remote-add", "--if-not-exists", "flathub", FLATHUB_URL]),
        Cmd::flatpak(&["remote-modify", "--no-filter", "--enable", "flathub"]),
    ]
}

pub fn cmd_copr_enable(slug: &str) -> Cmd { Cmd::rpm(&["copr", "enable", "-y", slug.trim()]) }
pub fn cmd_copr_remove(slug: &str) -> Cmd { Cmd::rpm(&["copr", "remove", "-y", slug.trim()]) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_repos() {
        for (id, k) in [("fedora", Kind::Fedora), ("updates-testing", Kind::Fedora), ("rpmfusion-free", Kind::RpmFusion), ("terra", Kind::Terra),
            ("terra-mesa", Kind::Terra), ("copr:copr.fedorainfracloud.org:a:b", Kind::Copr), ("google-chrome", Kind::ThirdParty)] {
            assert_eq!(kind_of(id), k, "{id}");
        }
    }

    #[test]
    fn terra_replacement_repos_are_never_enableable() {
        for id in ["terra-mesa", "terra-nvidia", "terra-extras", "terra-multimedia"] { assert!(!can_enable(id), "{id}"); }
        for id in ["terra", "terra-source", "fedora", "copr:x:y:z"] { assert!(can_enable(id), "{id}"); }
    }

    #[test]
    fn copr_slugs() {
        assert_eq!(copr_slug_from_id("copr:copr.fedorainfracloud.org:group_kde:stable").as_deref(), Some("@kde/stable"));
        assert_eq!(copr_slug_from_id("copr:copr.fedorainfracloud.org:atim:heroic").as_deref(), Some("atim/heroic"));
        assert_eq!(copr_slug_from_id("fedora"), None);
        for ok in ["atim/heroic", "@kde/stable", "a.b-c/p+q"] { assert!(is_valid_copr_slug(ok), "{ok}"); }
        for bad in ["", "atim", "a/b/c", "/x", "x/", "a b/c", "$(rm)/x", "a/b;c"] { assert!(!is_valid_copr_slug(bad), "{bad}"); }
    }

    #[test]
    fn parses_real_dnf5_repolist() {
        let out = "repo id                         repo name                         status\nfedora                          Fedora 45 - x86_64                enabled\nterra                           Terra 45                          enabled\nterra-source                    Terra 45 - Source                 disabled\nterra-mesa                      Terra 45 Mesa                     disabled\n";
        let r = parse_repolist(out);
        assert_eq!(r.len(), 4);
        assert_eq!(r[0].id, "fedora");
        assert_eq!(r[1], Repo { id: "terra".into(), name: "Terra 45".into(), enabled: true });
        assert!(!r[3].enabled && r[2].id == "terra-mesa");
        assert_eq!(r.iter().find(|r| r.id == "terra-source").unwrap().name, "Terra 45 - Source");
    }

    #[test]
    fn flathub_states() {
        assert_eq!(parse_flathub("flathub\tsystem,filtered\n"), FlathubState::Filtered);
        assert_eq!(parse_flathub("flathub\tsystem,disabled\n"), FlathubState::Disabled);
        assert_eq!(parse_flathub("flathub\tsystem\n"), FlathubState::Enabled);
        assert_eq!(parse_flathub("fedora\tx\n"), FlathubState::Missing);
    }

    #[test]
    fn command_privileges() {
        assert!(cmd_set_enabled("x", true).pkexec && cmd_copr_enable("a/b").pkexec && cmd_rpmfusion(true, true, "45").pkexec);
        assert!(cmds_flathub().iter().all(|c| !c.pkexec));
        assert!(cmd_rpmfusion(true, false, "45").argv.iter().all(|a| !a.contains("nonfree")));
    }
}

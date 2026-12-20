//! Terra (Fyra Labs) third-party Fedora repository: detection and enabling.
//!
//! Only the base `terra` repo is ever enabled here. The `terra-mesa`, `terra-nvidia`,
//! `terra-extras` and `terra-multimedia` sub-repos replace system packages and are left alone.

use crate::cmd::{dnf_bin, Cmd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerraStatus { Enabled, Disabled, Missing }

/// True for repo ids that belong to Terra (`terra`, `terra-extras`, `@terra`, …).
pub fn is_terra_repo(repo_id: &str) -> bool {
    let id = repo_id.trim().trim_start_matches('@').to_lowercase();
    id == "terra" || id.starts_with("terra-") || id.starts_with("terra_")
}

/// Look through `.repo` text for a `[terra…]` section and whether it is enabled.
pub fn status_from_repo_text(text: &str) -> TerraStatus {
    let (mut in_terra, mut found, mut enabled_any) = (false, false, false);
    let mut enabled = true;
    let flush = |in_terra: bool, enabled: bool, found: &mut bool, any: &mut bool| {
        if in_terra { *found = true; *any |= enabled; }
    };
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            flush(in_terra, enabled, &mut found, &mut enabled_any);
            in_terra = section.trim() == "terra";
            enabled = true;
        } else if in_terra {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "enabled" { enabled = matches!(v.trim(), "1" | "yes" | "true" | "on"); }
            }
        }
    }
    flush(in_terra, enabled, &mut found, &mut enabled_any);
    match (found, enabled_any) { (false, _) => TerraStatus::Missing, (true, true) => TerraStatus::Enabled, (true, false) => TerraStatus::Disabled }
}

/// `dnf repolist --all` rows look like `terra  Terra 45  enabled` (id first, status last).
pub fn status_from_repolist(output: &str) -> TerraStatus {
    let (mut found, mut enabled) = (false, false);
    for line in output.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(id), Some(state)) = (f.first(), f.last()) else { continue };
        if *id == "terra" && (*state == "enabled" || *state == "disabled") {
            found = true;
            enabled |= *state == "enabled";
        }
    }
    match (found, enabled) { (false, _) => TerraStatus::Missing, (true, true) => TerraStatus::Enabled, (true, false) => TerraStatus::Disabled }
}

/// Ask dnf itself (it knows every repo directory, including distro-shipped ones), then fall back
/// to reading `.repo` files.
pub fn status() -> TerraStatus {
    let o = crate::cmd::run(&[dnf_bin(), "repolist", "--all"], std::time::Duration::from_secs(40));
    match status_from_repolist(&o.stdout) {
        TerraStatus::Missing => status_from_files(),
        known => known,
    }
}

pub fn status_from_files() -> TerraStatus {
    let mut best = TerraStatus::Missing;
    for dir in ["/etc/yum.repos.d", "/etc/distro.repos.d", "/usr/share/dnf5/repos.d"] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for f in rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "repo")) {
            match std::fs::read_to_string(f).map(|t| status_from_repo_text(&t)) {
                Ok(TerraStatus::Enabled) => return TerraStatus::Enabled,
                Ok(TerraStatus::Disabled) => best = TerraStatus::Disabled,
                _ => {}
            }
        }
    }
    best
}

/// The official bootstrap, under a temporary repo id (`terra-bootstrap`) so it can never collide
/// with a `terra` repo that is already configured: install `terra-release` straight from Terra's URL. `--nogpgcheck`
/// applies only to that one bootstrap package, which then installs Terra's signing key and a
/// `terra.repo`; every later package is signature-checked. `$releasever` is expanded by dnf,
/// not by a shell (the command is never run through one).
pub fn cmd_enable() -> Cmd {
    Cmd::rpm(&["install", "-y", "--nogpgcheck", "--repofrompath", "terra-bootstrap,https://repos.fyralabs.com/terra$releasever", "terra-release"])
}

/// Re-enable an existing but disabled `terra` repo (dnf5 and dnf4 spell this differently).
pub fn cmd_reenable() -> Cmd {
    if dnf_bin() == "dnf5" {
        Cmd::rpm(&["config-manager", "setopt", "terra.enabled=1"])
    } else {
        Cmd::rpm(&["config-manager", "--set-enabled", "terra"])
    }
}

pub fn cmd_for(status: TerraStatus) -> Option<Cmd> {
    match status { TerraStatus::Enabled => None, TerraStatus::Disabled => Some(cmd_reenable()), TerraStatus::Missing => Some(cmd_enable()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_id_matching() {
        for id in ["terra", "@terra", "terra-extras", "Terra-Mesa"] { assert!(is_terra_repo(id), "{id}"); }
        for id in ["fedora", "terrarium", "copr:terra", "updates"] { assert!(!is_terra_repo(id), "{id}"); }
    }

    #[test]
    fn repo_file_status() {
        let on = "[terra]\nname=Terra $releasever\nbaseurl=https://repos.fyralabs.com/terra$releasever\nenabled=1\n[terra-source]\nenabled=0\n";
        assert_eq!(status_from_repo_text(on), TerraStatus::Enabled);
        assert_eq!(status_from_repo_text("[terra]\nenabled=0\n"), TerraStatus::Disabled);
        assert_eq!(status_from_repo_text("[terra]\nname=x\n"), TerraStatus::Enabled, "enabled defaults to 1");
        assert_eq!(status_from_repo_text("[terra-source]\nenabled=1\n[fedora]\nenabled=1\n"), TerraStatus::Missing);
        assert_eq!(status_from_repo_text(""), TerraStatus::Missing);
    }

    #[test]
    fn repolist_status() {
        let out = "repo id            repo name        status\nfedora             Fedora 45        enabled\nterra              Terra 45         enabled\nterra-mesa         Terra Mesa       disabled\n";
        assert_eq!(status_from_repolist(out), TerraStatus::Enabled);
        assert_eq!(status_from_repolist("terra  Terra  disabled\n"), TerraStatus::Disabled);
        assert_eq!(status_from_repolist("fedora Fedora enabled\nterra-mesa x enabled\n"), TerraStatus::Missing);
        assert_eq!(status_from_repolist(""), TerraStatus::Missing);
    }

    #[test]
    fn real_dnf5_repolist_from_perihelion() {
        let out = "terra                                                      Terra 45                                                  enabled\nterra-source                                               Terra 45 - Source                                        disabled\n";
        assert_eq!(status_from_repolist(out), TerraStatus::Enabled);
    }

    #[test]
    fn enable_command_is_pkexec_and_not_shell_expanded() {
        let c = cmd_enable();
        assert!(c.pkexec && c.argv.iter().any(|a| a.starts_with("terra-bootstrap,") && a.ends_with("terra$releasever")));
        assert!(c.argv.contains(&"terra-release".to_string()));
        assert!(!c.argv.iter().any(|a| a.contains("nvidia") || a.contains("mesa")));
        assert!(cmd_for(TerraStatus::Enabled).is_none());
    }
}

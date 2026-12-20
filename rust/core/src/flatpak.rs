//! Flatpak queries and commands (port of `syzygy.core.flatpak`). Flatpak authorizes through
//! its own polkit helper, so none of these commands are wrapped in `pkexec`.

use crate::cmd::{run, Cmd};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatpakEntry {
    pub name: String,
    pub application: String,
    pub version: String,
    pub branch: String,
    pub arch: String,
    pub origin: String,
    pub installation: String,
    pub size: String,
    pub is_runtime: bool,
}

/// '1.2 GB' → bytes. Handles ',' and '.' decimals; flatpak prints SI (1000-based) units.
pub fn parse_size(text: &str) -> u64 {
    let t = text.replace('\u{a0}', " ");
    let t = t.trim();
    let split = t.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let Ok(n) = num.replace(',', ".").parse::<f64>() else { return 0 };
    let mult: f64 = match unit.trim().to_lowercase().as_str() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "kb" => 1e3, "mb" => 1e6, "gb" => 1e9, "tb" => 1e12,
        "kib" => 1024.0, "mib" => 1048576.0, "gib" => 1073741824.0, "tib" => 1099511627776.0,
        _ => 1.0,
    };
    (n * mult) as u64
}

pub fn parse_list(output: &str, is_runtime: bool) -> Vec<FlatpakEntry> {
    output
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.to_lowercase().starts_with("name\t"))
        .filter_map(|line| {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() < 2 { return None; }
            let g = |i: usize, d: &str| p.get(i).map_or(d, |s| s.trim()).to_string();
            Some(FlatpakEntry {
                name: g(0, ""), application: g(1, ""), version: g(2, ""), branch: g(3, "stable"),
                arch: g(4, ""), origin: g(5, ""), installation: g(6, "system"), size: g(7, ""), is_runtime,
            })
        })
        .collect()
}

fn list(kind: &str) -> Vec<FlatpakEntry> {
    let out = run(&["flatpak", "list", kind, "--columns=name,application,version,branch,arch,origin,installation,size"], Duration::from_secs(25));
    parse_list(&out.stdout, kind == "--runtime")
}

pub fn list_installed_apps() -> Vec<FlatpakEntry> { list("--app") }

fn scope_flag(installation: &str) -> Vec<&'static str> {
    match installation { "user" => vec!["--user"], "system" => vec!["--system"], _ => vec![] }
}

/// Uninstall one ref; `ID/ARCH/BRANCH` keeps it unambiguous with several branches installed.
pub fn cmd_uninstall(app_id: &str, branch: &str, arch: &str, installation: &str) -> Cmd {
    let target = if branch.is_empty() && arch.is_empty() { app_id.to_string() } else { format!("{app_id}/{arch}/{branch}") };
    let mut args = vec!["uninstall", "-y", "--noninteractive"];
    args.extend(scope_flag(installation));
    args.push(&target);
    Cmd::flatpak(&args)
}

/// `flatpak repair --system` verifies the whole installation and needs root (no polkit helper).
pub fn cmd_repair_system() -> Cmd {
    let mut c = Cmd::flatpak(&["repair", "--system"]);
    c.pkexec = true;
    c
}

pub fn cmd_update_all() -> Cmd {
    Cmd::flatpak(&["update", "-y", "--noninteractive"])
}

pub fn cmd_install(app_id: &str, remote: &str) -> Cmd {
    Cmd::flatpak(&["install", "-y", "--noninteractive", if remote.is_empty() { "flathub" } else { remote }, app_id])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(parse_size("1.2 GB"), 1_200_000_000);
        assert_eq!(parse_size("1,5 MB"), 1_500_000);
        assert_eq!(parse_size("2 MiB"), 2 * 1024 * 1024);
        assert_eq!(parse_size("900 bytes"), 900);
        assert_eq!(parse_size("garbage"), 0);
        assert_eq!(parse_size(""), 0);
    }

    #[test]
    fn list_parsing() {
        let out = "Name\tApplication\n\
                   Firefox\torg.mozilla.firefox\t140.0\tstable\tx86_64\tflathub\tsystem\t250.1 MB\n\
                   \n\
                   OnlyTwo\tcom.example.Two\n";
        let e = parse_list(out, false);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].application.as_str(), e[0].origin.as_str(), e[0].installation.as_str()), ("org.mozilla.firefox", "flathub", "system"));
        assert_eq!((e[1].branch.as_str(), e[1].installation.as_str()), ("stable", "system"));
    }

    #[test]
    fn repair_needs_root_but_update_does_not() {
        let r = cmd_repair_system();
        assert!(r.pkexec && r.full_argv() == ["pkexec", "flatpak", "repair", "--system"]);
        let u = cmd_update_all();
        assert!(!u.pkexec && u.argv == ["flatpak", "update", "-y", "--noninteractive"]);
    }

    #[test]
    fn uninstall_command_targets_one_ref_in_the_right_scope() {
        let c = cmd_uninstall("org.x.App", "stable", "x86_64", "user");
        assert_eq!(c.argv, ["flatpak", "uninstall", "-y", "--noninteractive", "--user", "org.x.App/x86_64/stable"]);
        assert!(!c.pkexec);
        assert_eq!(cmd_uninstall("org.x.App", "", "", "").argv.last().unwrap(), "org.x.App");
        assert_eq!(cmd_install("org.x.App", "").argv.last().unwrap(), "org.x.App");
        assert!(cmd_install("org.x.App", "").argv.contains(&"flathub".to_string()));
    }
}

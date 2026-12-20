//! Flatpak Manager: remotes, local bundle/ref installs and per-app permission overrides
//! (port of `syzygy.core.fpm`). System-scope changes run through pkexec; per-user scope and
//! overrides run as you.

use crate::cmd::{run, Cmd};
use std::path::Path;
use std::time::Duration;

/// Values accepted by `flatpak override --filesystem=`.
pub const FILESYSTEM_PRESETS: [&str; 11] = ["home", "host", "host-os", "host-etc", "xdg-download", "xdg-documents", "xdg-pictures", "xdg-music", "xdg-videos", "xdg-config", "xdg-run/gvfs"];
/// Grants that weaken the sandbox badly enough to need a confirmation.
const BROAD: [&str; 4] = ["host", "host-os", "host-etc", "home"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote { pub name: String, pub title: String, pub url: String, pub options: String, pub enabled: bool }

impl Remote {
    pub fn installation(&self) -> &'static str { if self.options.split(',').any(|o| o.trim() == "user") { "user" } else { "system" } }
    pub fn filtered(&self) -> bool { self.options.contains("filtered") }
}

pub fn parse_remotes(out: &str) -> Vec<Remote> {
    out.lines().filter(|l| !l.trim().is_empty() && !l.to_lowercase().starts_with("name\t")).filter_map(|l| {
        let p: Vec<&str> = l.split('\t').map(str::trim).collect();
        let name = *p.first()?;
        if name.is_empty() { return None; }
        let get = |i: usize| p.get(i).copied().unwrap_or("").to_string();
        let title = get(1);
        let options = get(3);
        Some(Remote { name: name.into(), title: if title.is_empty() { name.into() } else { title }, url: get(2), enabled: !options.to_lowercase().contains("disabled"), options })
    }).collect()
}

pub fn list_remotes() -> Vec<Remote> {
    parse_remotes(&run(&["flatpak", "remotes", "--show-disabled", "--columns=name,title,url,options"], Duration::from_secs(15)).stdout)
}

pub fn is_valid_remote_name(n: &str) -> bool {
    let n = n.trim();
    n.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c))
}

pub fn is_valid_remote_url(u: &str) -> bool {
    let u = u.trim();
    ["https://", "http://", "file://", "oci+https://"].iter().any(|p| u.starts_with(p)) || u.ends_with(".flatpakrepo")
}

pub fn is_valid_filesystem(v: &str) -> bool {
    let v = v.trim();
    if v.is_empty() || v.contains(['\n', '\t']) { return false; }
    let base = v.split(':').next().unwrap_or("");
    FILESYSTEM_PRESETS.contains(&base) || base.starts_with('/') || base.starts_with("~/") || base.starts_with("xdg-")
}

pub fn is_broad_filesystem(v: &str) -> bool { BROAD.contains(&v.trim().split(':').next().unwrap_or("")) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind { Ref, Bundle, Repo }

impl FileKind {
    pub fn label(self) -> &'static str { match self { FileKind::Ref => "Installing from .flatpakref", FileKind::Bundle => "Installing Flatpak bundle", FileKind::Repo => "Adding remote from .flatpakrepo" } }
}

pub fn file_kind(path: &str) -> Option<FileKind> {
    match Path::new(path.trim()).extension()?.to_str()?.to_lowercase().as_str() {
        "flatpakref" => Some(FileKind::Ref), "flatpak" => Some(FileKind::Bundle), "flatpakrepo" => Some(FileKind::Repo), _ => None,
    }
}

/// Expand a leading `~/` so a pasted path works.
pub fn expand_home(p: &str) -> String {
    let p = p.trim();
    match (p.strip_prefix("~/"), std::env::var("HOME")) { (Some(rest), Ok(h)) => format!("{h}/{rest}"), _ => p.to_string() }
}

pub fn get_overrides(app_id: &str) -> String {
    if app_id.is_empty() { return String::new(); }
    let o = run(&["flatpak", "override", "--user", "--show", app_id], Duration::from_secs(10));
    let t = o.stdout.trim();
    if t.is_empty() { "(no overrides)".into() } else { t.into() }
}

// ----------------------------------------------------------------------------- commands
// System-scope changes (system remotes, system-wide installs) run through pkexec: root, with a
// polkit prompt, is the visible privilege boundary. Per-user scope never gets root – as root it
// would act on root's own Flatpak installation instead of yours. Overrides are always `--user`.
fn flatpak(args: &[&str], privileged: bool) -> Cmd {
    let mut argv = vec!["flatpak".to_string()];
    argv.extend(args.iter().map(|s| s.to_string()));
    Cmd { argv, pkexec: privileged }
}

fn scope(user: bool) -> (&'static str, bool) { if user { ("--user", false) } else { ("--system", true) } }

pub fn cmd_add_remote(name: &str, url: &str, user: bool) -> Cmd {
    let (flag, root) = scope(user);
    flatpak(&["remote-add", "--if-not-exists", flag, name.trim(), url.trim()], root)
}
pub fn cmd_remove_remote(name: &str, installation: &str) -> Cmd {
    flatpak(&["remote-delete", "--force", &format!("--{installation}"), name], installation != "user")
}
pub fn cmd_toggle_remote(name: &str, enable: bool, installation: &str) -> Cmd {
    flatpak(&["remote-modify", &format!("--{installation}"), if enable { "--enable" } else { "--disable" }, name], installation != "user")
}
/// Installs system-wide (needs root), like `flatpak install` does by default.
pub fn cmd_install_file(path: &str) -> Option<Cmd> {
    let path = path.trim();
    Some(match file_kind(path)? {
        FileKind::Bundle => flatpak(&["install", "--system", "-y", "--noninteractive", "--bundle", path], true),
        FileKind::Repo => {
            let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("remote");
            let name: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || "_.-".contains(c) { c } else { '-' }).collect();
            flatpak(&["remote-add", "--if-not-exists", "--system", if name.is_empty() { "remote" } else { &name }, path], true)
        }
        FileKind::Ref => flatpak(&["install", "--system", "-y", "--noninteractive", "--from", path], true),
    })
}
pub fn cmd_grant(app: &str, fs: &str) -> Cmd { flatpak(&["override", "--user", &format!("--filesystem={}", fs.trim()), app], false) }
pub fn cmd_revoke(app: &str, fs: &str) -> Cmd { flatpak(&["override", "--user", &format!("--nofilesystem={}", fs.trim()), app], false) }
pub fn cmd_reset(app: &str) -> Cmd { flatpak(&["override", "--user", "--reset", app], false) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remotes_with_state() {
        let r = parse_remotes("flathub\tFlathub\thttps://dl.flathub.org/repo/\tsystem,filtered\nbeta\t\thttps://x/\tuser,disabled\n");
        assert_eq!(r.len(), 2);
        assert!(r[0].enabled && r[0].filtered() && r[0].installation() == "system");
        assert!(!r[1].enabled && r[1].installation() == "user" && r[1].title == "beta");
    }

    #[test]
    fn validation() {
        for ok in ["flathub-beta", "a.b_c", "x1"] { assert!(is_valid_remote_name(ok), "{ok}"); }
        for bad in ["", "-x", "a b", "a/b", "a;b"] { assert!(!is_valid_remote_name(bad), "{bad}"); }
        assert!(is_valid_remote_url("https://x/y.flatpakrepo") && is_valid_remote_url("oci+https://r") && !is_valid_remote_url("ftp://x") && !is_valid_remote_url("flathub"));
        for ok in ["home", "xdg-download:ro", "/mnt/games", "~/Games:create", "xdg-run/gvfs"] { assert!(is_valid_filesystem(ok), "{ok}"); }
        for bad in ["", "games", "a\nb", "foo:ro"] { assert!(!is_valid_filesystem(bad), "{bad}"); }
        assert!(is_broad_filesystem("home") && is_broad_filesystem("host:ro") && !is_broad_filesystem("xdg-download"));
    }

    #[test]
    fn install_commands_by_file_type() {
        assert_eq!(file_kind("/a/b.FLATPAKREF"), Some(FileKind::Ref));
        assert_eq!(file_kind("/a/b.txt"), None);
        assert!(cmd_install_file("/a/b.flatpak").unwrap().argv.contains(&"--bundle".into()));
        assert!(cmd_install_file("/a/b.flatpakref").unwrap().argv.contains(&"--from".into()));
        let repo = cmd_install_file("/a/My Repo!.flatpakrepo").unwrap();
        assert!(repo.argv.contains(&"My-Repo-".to_string()), "{:?}", repo.argv);
        assert!(cmd_install_file("/a/b.zip").is_none());
    }

    #[test]
    fn system_scope_uses_pkexec_and_user_scope_never_does() {
        for c in [cmd_add_remote("n", "https://u", false), cmd_remove_remote("n", "system"), cmd_toggle_remote("n", true, "system"),
            cmd_install_file("/a/b.flatpak").unwrap(), cmd_install_file("/a/b.flatpakref").unwrap(), cmd_install_file("/a/b.flatpakrepo").unwrap()] {
            assert!(c.pkexec && c.argv.contains(&"--system".to_string()), "{:?}", c.argv);
        }
        for c in [cmd_add_remote("n", "https://u", true), cmd_remove_remote("n", "user"), cmd_toggle_remote("n", false, "user"), cmd_grant("a.b.c", "home"), cmd_revoke("a.b.c", "home"), cmd_reset("a.b.c")] {
            assert!(!c.pkexec && c.argv.contains(&"--user".to_string()), "{:?}", c.argv);
        }
        assert!(cmd_remove_remote("flathub", "system").argv.contains(&"--system".to_string()));
    }
}

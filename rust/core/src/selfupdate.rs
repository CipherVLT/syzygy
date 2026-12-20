//! How Syzygy itself is installed and how it updates itself.
//!
//! Update = build the latest `main` as the user (`syzygy-self-update build`), then copy the one
//! binary into place (`syzygy-self-update install`) – through pkexec when the install directory is
//! not writable by the user (the default `/usr/local/bin`), directly for `--user` installs.

use crate::cmd::{run, Cmd};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const SOURCE_REPO: &str = "CipherVLT/syzygy";
pub const REF: &str = "main";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Running from a cargo target directory (`cargo run`): update with git pull.
    Dev,
    /// Installed by `install.sh`; `updater` is the helper next to the binary.
    Installed { updater: PathBuf, needs_root: bool },
    /// Installed somewhere without the updater helper.
    Unmanaged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info { pub mode: Mode, pub version: String, pub commit: String, pub exe: PathBuf }

pub fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".syzygy-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) { Ok(_) => { let _ = std::fs::remove_file(&probe); true } Err(_) => false }
}

pub fn detect_mode(exe: &Path) -> Mode {
    if exe.components().any(|c| c.as_os_str() == "target") { return Mode::Dev; }
    let Some(dir) = exe.parent() else { return Mode::Unmanaged };
    let updater = dir.join("syzygy-self-update");
    if updater.is_file() { Mode::Installed { needs_root: !dir_writable(dir), updater } } else { Mode::Unmanaged }
}

pub fn info(version: &str, commit: &str) -> Info {
    let exe = std::env::current_exe().ok().and_then(|p| std::fs::canonicalize(p).ok()).unwrap_or_default();
    Info { mode: detect_mode(&exe), version: version.into(), commit: commit.into(), exe }
}

/// Newest commit on the configured branch (full sha), or None when offline / rate limited.
pub fn latest_commit() -> Option<String> {
    let url = format!("https://api.github.com/repos/{SOURCE_REPO}/commits/{REF}");
    let o = run(&["curl", "-fsSL", "--max-time", "10", "-H", "Accept: application/vnd.github.sha", &url], Duration::from_secs(15));
    parse_sha(&o.stdout)
}

pub fn parse_sha(s: &str) -> Option<String> {
    let s = s.trim();
    (s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())).then(|| s.to_lowercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status { UpToDate, Available, Unknown }

pub fn compare(installed_commit: &str, latest_full: Option<&str>) -> Status {
    let Some(latest) = latest_full else { return Status::Unknown };
    if installed_commit.len() < 7 || installed_commit == "unknown" { return Status::Unknown; }
    if latest.starts_with(&installed_commit.to_lowercase()) { Status::UpToDate } else { Status::Available }
}

pub fn staged_binary() -> PathBuf {
    let base = std::env::var("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache"));
    base.join("syzygy/update/syzygy")
}

pub fn cargo_available() -> bool {
    let home = std::env::var("HOME").unwrap_or_default();
    crate::cmd::which("cargo") || Path::new(&home).join(".cargo/bin/cargo").exists()
}

/// Two steps: build as the user, then install (pkexec only when the install dir needs it).
pub fn cmds_update(updater: &Path, needs_root: bool) -> Vec<Cmd> {
    let u = updater.to_string_lossy().to_string();
    let stage = staged_binary().to_string_lossy().to_string();
    let build = Cmd::user(&[&u, "build"]);
    let install = if needs_root { Cmd::root(&[&u, "install", &stage]) } else { Cmd::user(&[&u, "install", &stage]) };
    vec![build, install]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha_parsing_and_comparison() {
        let full = "2b3724c0123456789012345678901234567890ab";
        assert_eq!(parse_sha(&format!("{full}\n")).as_deref(), Some(full));
        assert!(parse_sha("<html>rate limited</html>").is_none() && parse_sha("abc").is_none());
        assert_eq!(compare("2b3724c", Some(full)), Status::UpToDate);
        assert_eq!(compare("2B3724C", Some(full)), Status::UpToDate);
        assert_eq!(compare("1111111", Some(full)), Status::Available);
        assert_eq!(compare("unknown", Some(full)), Status::Unknown);
        assert_eq!(compare("2b3724c", None), Status::Unknown);
    }

    #[test]
    fn dev_builds_are_not_self_updated() {
        assert_eq!(detect_mode(Path::new("/home/u/syzygy/rust/target/release/syzygy")), Mode::Dev);
        assert_eq!(detect_mode(Path::new("/nonexistent/bin/syzygy")), Mode::Unmanaged);
    }

    #[test]
    fn update_builds_unprivileged_and_installs_with_pkexec_when_needed() {
        let c = cmds_update(Path::new("/usr/local/bin/syzygy-self-update"), true);
        assert!(!c[0].pkexec && c[0].argv[1] == "build");
        assert!(c[1].pkexec && c[1].argv[1] == "install" && c[1].argv[2].ends_with("syzygy/update/syzygy"));
        assert!(!cmds_update(Path::new("/x/syzygy-self-update"), false)[1].pkexec);
    }
}

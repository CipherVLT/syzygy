//! Housekeeping actions and dashboard metrics (port of `syzygy.core.maintenance` + the action list
//! of the Python Maintenance tab). Pure data: the UI decides how to present and confirm them.

use crate::cmd::{dnf_bin, run, Cmd};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `/boot/grub2/grub.cfg` is the real config on Fedora 34+ (BIOS and UEFI); the copy under
/// `/boot/efi/EFI/fedora` is a stub that must never be overwritten.
pub const GRUB_CFG: &str = "/boot/grub2/grub.cfg";
const CACHE_DIRS: [&str; 2] = ["/var/cache/libdnf5", "/var/cache/dnf"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category { Dnf, Rpm, Boot, Logs, Flatpak }

impl Category {
    pub const ALL: [Category; 5] = [Category::Dnf, Category::Rpm, Category::Boot, Category::Logs, Category::Flatpak];
    pub fn label(self) -> &'static str {
        match self { Category::Dnf => "DNF", Category::Rpm => "RPM", Category::Boot => "Boot", Category::Logs => "Logs", Category::Flatpak => "Flatpak" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key { Autoremove, Clean, Check, RpmDb, Initramfs, Grub, Journal, FlatpakUnused, FlatpakRepair }

pub struct Action {
    pub key: Key,
    pub title: &'static str,
    pub description: &'static str,
    pub button: &'static str,
    pub category: Category,
    /// Shown inline before the action runs (two-step confirm); `None` = runs on one click.
    pub confirm: Option<&'static str>,
    pub danger: bool,
}

pub const ACTIONS: [Action; 9] = [
    Action { key: Key::Autoremove, title: "Remove unused packages", button: "Preview & remove", category: Category::Dnf, danger: false,
        description: "Uninstall dependencies nothing needs any more (dnf autoremove). You see exactly what would go before anything is removed.",
        confirm: Some("Review the list in the output below. Packages you rely on but never installed explicitly can show up here. Remove them?") },
    Action { key: Key::Clean, title: "Clean package cache", button: "Clean cache", category: Category::Dnf, danger: false,
        description: "Delete downloaded packages and cached metadata. The next DNF run downloads metadata again.", confirm: None },
    Action { key: Key::Check, title: "Check package database", button: "Run check", category: Category::Dnf, danger: false,
        description: "Look for broken dependencies, duplicates and obsoleted packages (read-only).", confirm: None },
    Action { key: Key::RpmDb, title: "Rebuild RPM database", button: "Rebuild", category: Category::Rpm, danger: false,
        description: "Fixes 'rpmdb open failed' and similar corruption errors.",
        confirm: Some("Don't run other package operations until this finishes. Rebuild the RPM database?") },
    Action { key: Key::Initramfs, title: "Regenerate initramfs", button: "Regenerate", category: Category::Boot, danger: false,
        description: "Rebuild the boot images for every installed kernel with dracut – after driver, LUKS or plymouth changes.",
        confirm: Some("Takes a few minutes; don't power off while it runs. Regenerate for all installed kernels?") },
    Action { key: Key::Grub, title: "Update GRUB configuration", button: "Update GRUB", category: Category::Boot, danger: false,
        description: "Regenerate /boot/grub2/grub.cfg (the correct path for BIOS and UEFI on Fedora 34+).",
        confirm: Some("Regenerate /boot/grub2/grub.cfg with grub2-mkconfig?") },
    Action { key: Key::Journal, title: "Trim system journal", button: "Vacuum", category: Category::Logs, danger: false,
        description: "Delete journal entries older than two weeks.", confirm: None },
    Action { key: Key::FlatpakUnused, title: "Remove unused Flatpak runtimes", button: "Preview & clean up", category: Category::Flatpak, danger: false,
        description: "Uninstall runtimes and extensions that no installed app uses any more. You see the exact list first; runtimes your apps need are kept.",
        confirm: Some("Review the list in the output below. Flatpak removes only what no installed app depends on. Remove those?") },
    Action { key: Key::FlatpakRepair, title: "Repair Flatpak installation", button: "Repair", category: Category::Flatpak, danger: false,
        description: "Verify the system Flatpak installation and re-download damaged objects.",
        confirm: Some("This can take a while on large installations. Repair now?") },
];

pub fn command(key: Key) -> Cmd {
    let dnf = dnf_bin();
    match key {
        Key::Autoremove => Cmd::root(&[dnf, "autoremove", "-y"]),
        Key::Clean => Cmd::root(&[dnf, "clean", "all"]),
        Key::Check => Cmd::user(&[dnf, "check"]),
        Key::RpmDb => Cmd::root(&["rpm", "--rebuilddb"]),
        Key::Initramfs => crate::initramfs::cmd_regenerate_all(),
        Key::Grub => Cmd::root(&["grub2-mkconfig", "-o", GRUB_CFG]),
        Key::Journal => Cmd::root(&["journalctl", "--vacuum-time=2weeks"]),
        Key::FlatpakUnused => Cmd::user(&["flatpak", "uninstall", "--unused", "-y", "--noninteractive"]),
        Key::FlatpakRepair => crate::flatpak::cmd_repair_system(),
    }
}

/// Read-only dry run shown before a destructive action (no root needed).
pub fn preview(key: Key) -> Option<Cmd> {
    match key {
        Key::Autoremove => Some(lenient(&[dnf_bin(), "autoremove", "--assumeno"])),
        // `--assumeno` answers the "Proceed?" prompt with No, so this can only list, never remove.
        Key::FlatpakUnused => Some(flatpak_unused_preview()),
        _ => None,
    }
}

/// Flatpak has no documented dry-run flag, but `--assumeno` answers the prompt with No where it is
/// supported. Where it isn't, flatpak rejects the unknown option and removes nothing; we then say
/// so, and the user can still decide to go ahead from the confirm step.
fn flatpak_unused_preview() -> Cmd {
    const SCRIPT: &str = r#"out=$("$@" 2>&1); echo "$out"
case "$out" in
  *nknown*option*|*nrecognized*|*nvalid*option*) echo; echo "This Flatpak version can't preview. Nothing was removed. Flatpak only removes runtimes that no installed app needs." ;;
esac
exit 0"#;
    Cmd::user(&["sh", "-c", SCRIPT, "syzygy-preview", "flatpak", "uninstall", "--unused", "--assumeno", "--noninteractive"])
}

/// Dry runs end by declining the transaction, which makes the tool exit non-zero. Wrap them so the
/// panel shows the list as a normal result; the output (including any real error) is still shown.
fn lenient(args: &[&str]) -> Cmd {
    let mut a = vec!["sh", "-c", "\"$@\"; exit 0", "syzygy-preview"];
    a.extend_from_slice(args);
    Cmd::user(&a)
}

// ----------------------------------------------------------------------------- metrics
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub dnf_cache: String,
    pub journal: String,
    pub kernels: usize,
    /// `None` = can't tell (`/boot/grub2` is root-only on Fedora).
    pub grub_cfg: Option<bool>,
}

/// Bytes under `dir`, or `None` if the directory exists but can't be read (root-only caches).
pub fn dir_size(dir: &Path) -> Option<u64> {
    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    let mut first = true;
    while let Some(d) = stack.pop() {
        let rd = match std::fs::read_dir(&d) {
            Ok(rd) => rd,
            Err(_) if first => return None,
            Err(_) => continue,
        };
        first = false;
        for e in rd.filter_map(Result::ok) {
            let Ok(md) = e.path().symlink_metadata() else { continue };
            if md.is_dir() { stack.push(e.path()); } else { total += md.len(); }
        }
    }
    Some(total)
}

pub fn parse_journal_usage(out: &str) -> String {
    let Some(rest) = out.split("take up ").nth(1) else { return String::new() };
    let mut t = rest.split_whitespace();
    let first = t.next().unwrap_or("");
    // "1.2G" is complete; "1.2 GiB" has the unit as the next word.
    if first.ends_with(|c: char| c.is_ascii_alphabetic()) { first.to_string() } else { format!("{first} {}", t.next().unwrap_or("")).trim().to_string() }
}

pub fn get_stats() -> Stats {
    let mut size = Some(0u64);
    for d in CACHE_DIRS.iter().map(Path::new).filter(|d| d.is_dir()) {
        size = match (size, dir_size(d)) { (Some(a), Some(b)) => Some(a + b), _ => None };
    }
    let dnf_cache = match size { Some(0) => "empty".into(), Some(b) => crate::installed::human_size(b), None => "root-only".into() };
    let journal = parse_journal_usage(&run(&["journalctl", "--disk-usage"], Duration::from_secs(15)).stdout);
    let kernels = run(&["rpm", "-q", "kernel-core"], Duration::from_secs(10)).stdout.lines().filter(|l| l.starts_with("kernel-core")).count();
    let grub_cfg = match std::fs::metadata(GRUB_CFG) {
        Ok(_) => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => None,
        Err(_) => Some(false),
    };
    Stats { dnf_cache, journal, kernels, grub_cfg }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privileged_commands_use_pkexec_and_read_only_ones_dont() {
        for key in [Key::Autoremove, Key::Clean, Key::RpmDb, Key::Initramfs, Key::Grub, Key::Journal, Key::FlatpakRepair] {
            assert!(command(key).pkexec, "{key:?}");
        }
        for key in [Key::Check, Key::FlatpakUnused] {
            assert!(!command(key).pkexec, "{key:?} must not use pkexec");
        }
        for k in [Key::Autoremove, Key::FlatpakUnused] {
            let p = preview(k).unwrap();
            assert!(!p.pkexec && p.argv.contains(&"--assumeno".to_string()), "{k:?} preview must be unprivileged and answer No");
            assert!(!p.argv.contains(&"-y".to_string()));
        }
        let real = command(Key::FlatpakUnused).argv;
        assert!(real.contains(&"--unused".to_string()) && !real.iter().any(|a| a == "--all" || a.starts_with("--delete")));
    }

    #[test]
    fn grub_targets_the_real_config_not_the_efi_stub() {
        let c = command(Key::Grub);
        assert_eq!(c.argv.last().unwrap(), "/boot/grub2/grub.cfg");
        assert!(!c.argv.iter().any(|a| a.contains("/boot/efi")));
    }

    #[test]
    fn every_action_has_a_command_and_destructive_ones_confirm() {
        for a in &ACTIONS { assert!(!command(a.key).argv.is_empty()); }
        for k in [Key::Autoremove, Key::RpmDb, Key::Grub, Key::Initramfs, Key::FlatpakUnused] {
            if matches!(k, Key::Autoremove | Key::FlatpakUnused) { assert!(preview(k).is_some(), "{k:?} needs a dry run"); }
            assert!(ACTIONS.iter().find(|a| a.key == k).unwrap().confirm.is_some(), "{k:?}");
        }
    }

    #[test]
    fn journal_and_dir_size() {
        assert_eq!(parse_journal_usage("Archived and active journals take up 1.2G in the file system."), "1.2G");
        assert_eq!(parse_journal_usage("journals take up 96.0 MiB in the file system."), "96.0 MiB");
        assert_eq!(parse_journal_usage("nothing"), "");
        let dir = std::env::temp_dir().join(format!("syz-maint-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/f"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.join("g"), vec![0u8; 24]).unwrap();
        assert_eq!(dir_size(&dir), Some(1024));
        assert_eq!(dir_size(&dir.join("missing")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

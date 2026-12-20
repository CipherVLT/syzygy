//! Initramfs follow-up after a kernel update.
//!
//! Fedora's kernel packages normally build an initramfs themselves when they install. Rebuilding
//! afterwards is a cheap safety net, and it matters most for third-party kernels (CachyOS, …).
//! NOTE: a bare `dracut -f` only rebuilds the initramfs of the kernel that is *running now*, which
//! after an update is the old one – so we always use `--regenerate-all`, which covers the new kernel.

use crate::cmd::{which, Cmd};
use crate::glob::fnmatch;
use std::path::PathBuf;

/// Packages that contain a bootable kernel or its modules (not headers, tools or macros).
pub fn is_kernel_package(name: &str) -> bool {
    const SKIP: [&str; 6] = ["kernel-headers", "kernel-tools*", "kernel-srpm-macros", "kernel-rpm-macros", "kernel-doc", "*-devel*"];
    (name == "kernel" || name.starts_with("kernel-")) && !SKIP.iter().any(|p| fnmatch(p, name))
}

pub fn dracut_available() -> bool { which("dracut") }

/// Rebuild the initramfs for every installed kernel (needs root).
pub fn cmd_regenerate_all() -> Cmd {
    Cmd { argv: vec!["dracut".into(), "--regenerate-all".into(), "--force".into()], pkexec: true }
}

fn marker() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("syzygy-next/initramfs-pending")
}

/// Remember across restarts that a kernel was installed and the initramfs hasn't been rebuilt.
pub fn set_pending(on: bool) {
    let path = marker();
    if on {
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let _ = std::fs::write(path, "1");
    } else {
        let _ = std::fs::remove_file(path);
    }
}

pub fn pending() -> bool { marker().exists() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_detection() {
        for n in ["kernel", "kernel-core", "kernel-modules", "kernel-modules-extra", "kernel-cachyos", "kernel-cachyos-core", "kernel-cachyos-modules", "kernel-cachyos-lts"] {
            assert!(is_kernel_package(n), "{n}");
        }
        for n in ["kernel-headers", "kernel-tools", "kernel-tools-libs", "kernel-devel", "kernel-cachyos-devel", "kernel-cachyos-devel-matched", "kernel-srpm-macros", "kernel-rpm-macros", "kernelshark", "kexec-tools"] {
            assert!(!is_kernel_package(n), "{n}");
        }
    }

    #[test]
    fn regenerate_covers_every_kernel_with_root() {
        let c = cmd_regenerate_all();
        assert_eq!(c.full_argv(), ["pkexec", "dracut", "--regenerate-all", "--force"]);
        assert!(!c.argv.contains(&"--kver".to_string()));
    }
}

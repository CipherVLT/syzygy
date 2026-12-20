//! Installed kernels, boot default and safe removal (port of `syzygy.core.kernels`).
//! Removal targets the exact NEVRAs of one kernel build, never a glob over all kernels, and the
//! running kernel can't be removed.

use crate::cmd::{dnf_bin, run, which, Cmd};
use std::path::Path;
use std::time::Duration;

const LOADER_GUID: &str = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";
const NEVER_REMOVE: [&str; 5] = ["kernel-headers", "kernel-tools", "kernel-tools-libs", "kernel-srpm-macros", "kernel-cross-headers"];
pub const DEFAULT_INSTALLONLY_LIMIT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend { SystemdBoot, Grubby, Grub }

impl Backend {
    pub fn label(self) -> &'static str { match self { Backend::SystemdBoot => "systemd-boot", Backend::Grubby => "grubby", Backend::Grub => "grub2-set-default" } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelEntry {
    /// `VERSION-RELEASE.ARCH`, equal to `uname -r` for this kernel.
    pub version: String,
    pub package_name: String,
    pub is_running: bool,
    pub is_default: bool,
    pub install_date: String,
    pub flavor: String,
    /// Exact NEVRAs of this build (core, modules, modules-extra, devel, …).
    pub packages: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub kernels: Vec<KernelEntry>,
    pub running: String,
    /// `None` when the boot default can't be read without root.
    pub default: Option<String>,
    pub installonly_limit: usize,
    pub backend: Option<Backend>,
}

/// Natural sort key, so 6.11 > 6.9.
pub fn version_key(v: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut chars = v.chars().peekable();
    while let Some(&c) = chars.peek() {
        let digit = c.is_ascii_digit();
        let mut s = String::new();
        while let Some(&d) = chars.peek() { if d.is_ascii_digit() == digit { s.push(d); chars.next(); } else { break; } }
        out.push(if digit { (0, s.parse().unwrap_or(0), String::new()) } else { (1, 0, s) });
    }
    out
}

pub fn is_default_entry(default: Option<&str>, version: &str) -> bool {
    let Some(d) = default else { return false };
    let d = d.trim_end_matches(".conf");
    d.ends_with(&format!("-{version}")) || d.ends_with(&format!("vmlinuz-{version}"))
}

/// Group `rpm -qa kernel*` rows (NAME \t VR.ARCH \t DATE \t NEVRA) into kernels, newest first.
pub fn parse_kernel_packages(out: &str, running: &str, default: Option<&str>) -> Vec<KernelEntry> {
    let rows: Vec<[&str; 4]> = out.lines().filter_map(|l| {
        let p: Vec<&str> = l.split('\t').map(str::trim).collect();
        (p.len() >= 4 && p[0].starts_with("kernel")).then(|| [p[0], p[1], p[2], p[3]])
    }).collect();
    let cores: Vec<&[&str; 4]> = rows.iter().filter(|r| r[0].ends_with("-core") && !r[0].ends_with("-modules-core")).collect();
    let flavors: Vec<&str> = cores.iter().map(|r| &r[0][..r[0].len() - 5]).collect();
    let mut entries: Vec<KernelEntry> = cores.iter().map(|c| {
        let flavor = &c[0][..c[0].len() - 5];
        let rivals: Vec<&&str> = flavors.iter().filter(|f| **f != flavor && f.starts_with(&format!("{flavor}-"))).collect();
        let mut packages: Vec<String> = rows.iter().filter(|r| {
            r[1] == c[1] && (r[0] == flavor || r[0].starts_with(&format!("{flavor}-")))
                && !NEVER_REMOVE.contains(&r[0])
                && !rivals.iter().any(|rv| r[0] == **rv || r[0].starts_with(&format!("{rv}-")))
        }).map(|r| r[3].to_string()).collect();
        packages.sort();
        KernelEntry { version: c[1].into(), package_name: format!("{}-{}", c[0], c[1]), is_running: c[1] == running, is_default: is_default_entry(default, c[1]),
            install_date: c[2].into(), flavor: flavor.into(), packages }
    }).collect();
    entries.sort_by(|a, b| version_key(&b.version).cmp(&version_key(&a.version)));
    entries
}

pub fn removal_block_reason(e: &KernelEntry, total: usize) -> Option<&'static str> {
    if e.is_running { Some("This is the running kernel – reboot into another kernel first.") }
    else if total <= 1 { Some("This is the only installed kernel.") }
    else { None }
}

pub fn installonly_limit_from(conf: &str) -> usize {
    conf.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == "installonly_limit")
        .and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(DEFAULT_INSTALLONLY_LIMIT)
}

fn read_efivar(name: &str, dir: &Path) -> Option<String> {
    let data = std::fs::read(dir.join(format!("{name}-{LOADER_GUID}"))).ok()?;
    let units: Vec<u16> = data.get(4..)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let s = String::from_utf16_lossy(&units).trim_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn detect_backend() -> Option<Backend> {
    let efi = Path::new("/sys/firmware/efi/efivars");
    if read_efivar("LoaderInfo", efi).is_some() && which("bootctl") { Some(Backend::SystemdBoot) }
    else if which("grubby") { Some(Backend::Grubby) }
    else if which("grub2-set-default") { Some(Backend::Grub) }
    else { None }
}

fn default_kernel(backend: Option<Backend>) -> Option<String> {
    if backend == Some(Backend::SystemdBoot) {
        if let Some(e) = read_efivar("LoaderEntryDefault", Path::new("/sys/firmware/efi/efivars")) { return Some(e.trim_end_matches(".conf").to_string()); }
    }
    if which("grubby") {
        let o = run(&["grubby", "--default-kernel"], Duration::from_secs(10));
        if o.ok && !o.stdout.trim().is_empty() { return Some(o.stdout.trim().to_string()); }
    }
    None
}

impl Report {
    /// Record a boot default read later (e.g. with admin rights) and refresh the badges.
    pub fn apply_default(&mut self, default: String) {
        for k in &mut self.kernels { k.is_default = is_default_entry(Some(&default), &k.version); }
        self.default = Some(default);
    }
}

/// `grubby --default-kernel` needs root on Fedora; one pkexec prompt reads it.
pub fn read_default_privileged() -> Option<String> {
    let o = run(&["pkexec", "grubby", "--default-kernel"], Duration::from_secs(90));
    let line = o.stdout.lines().map(str::trim).find(|l| !l.is_empty())?.to_string();
    (o.ok && line.contains("vmlinuz")).then_some(line)
}

pub fn get_report() -> Report {
    let o = run(&["rpm", "-qa", "kernel*", "--qf", "%{NAME}\t%{VERSION}-%{RELEASE}.%{ARCH}\t%{INSTALLTIME:date}\t%{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}\n"], Duration::from_secs(20));
    let running = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string();
    let backend = detect_backend();
    let default = default_kernel(backend);
    let limit = installonly_limit_from(&std::fs::read_to_string("/etc/dnf/dnf.conf").unwrap_or_default());
    Report { kernels: parse_kernel_packages(&o.stdout, &running, default.as_deref()), running, default, installonly_limit: limit, backend }
}

const SET_DEFAULT_SCRIPT: &str = r#"set -e
V="$1"
if [ -d /sys/firmware/efi ] && command -v bootctl >/dev/null 2>&1 && bootctl is-installed >/dev/null 2>&1; then
    for d in /boot/loader/entries /efi/loader/entries /boot/efi/loader/entries; do
        for f in "$d"/*"$V".conf; do
            if [ -e "$f" ]; then echo "systemd-boot entry: $f"; exec bootctl set-default "$(basename "$f")"; fi
        done
    done
fi
if command -v grubby >/dev/null 2>&1; then exec grubby --set-default "/boot/vmlinuz-$V"; fi
if command -v grub2-set-default >/dev/null 2>&1; then
    for f in /boot/loader/entries/*"$V".conf; do
        if [ -e "$f" ]; then ID="$(basename "$f" .conf)"; echo "GRUB entry: $ID"; grub2-set-default "$ID"; echo "Default set."; exit 0; fi
    done
    echo "No boot entry for $V in /boot/loader/entries" >&2; exit 1
fi
echo "No boot-loader tool found (grubby, bootctl or grub2-set-default)." >&2
exit 1
"#;

/// The kernel version is passed as a positional argument ($1), never spliced into the script.
pub fn cmd_set_default(version: &str) -> Cmd {
    Cmd::root(&["bash", "-c", SET_DEFAULT_SCRIPT, "syzygy-set-default", version])
}

pub fn cmd_remove(e: &KernelEntry) -> Cmd {
    let mut a = vec![dnf_bin().to_string(), "remove".into(), "-y".into()];
    if e.packages.is_empty() { a.push(e.package_name.clone()); } else { a.extend(e.packages.iter().cloned()); }
    Cmd { argv: a, pkexec: true }
}

pub fn cmd_install_latest() -> Cmd { Cmd::rpm(&["upgrade", "-y", "--refresh", "kernel*"]) }

#[cfg(test)]
mod tests {
    use super::*;

    const RPM: &str = "kernel\t6.17.4-300.fc45.x86_64\tMon Dec 1\tkernel-6.17.4-300.fc45.x86_64\nkernel-core\t6.17.4-300.fc45.x86_64\tMon Dec 1\tkernel-core-6.17.4-300.fc45.x86_64\nkernel-modules\t6.17.4-300.fc45.x86_64\tMon Dec 1\tkernel-modules-6.17.4-300.fc45.x86_64\nkernel-modules-core\t6.17.4-300.fc45.x86_64\tMon Dec 1\tkernel-modules-core-6.17.4-300.fc45.x86_64\nkernel-core\t6.9.1-200.fc45.x86_64\tMon Oct 6\tkernel-core-6.9.1-200.fc45.x86_64\nkernel-modules\t6.9.1-200.fc45.x86_64\tMon Oct 6\tkernel-modules-6.9.1-200.fc45.x86_64\nkernel-headers\t6.17.4-300.fc45.x86_64\tMon Dec 1\tkernel-headers-6.17.4-300.fc45.x86_64\nkernel-tools\t6.17.4-300.fc45.x86_64\tMon Dec 1\tkernel-tools-6.17.4-300.fc45.x86_64\nkernel-cachyos-core\t7.3.10-1.cachyos1.fc45.x86_64\tSun Dec 20\tkernel-cachyos-core-7.3.10-1.cachyos1.fc45.x86_64\nkernel-cachyos-modules\t7.3.10-1.cachyos1.fc45.x86_64\tSun Dec 20\tkernel-cachyos-modules-7.3.10-1.cachyos1.fc45.x86_64\n";

    #[test]
    fn groups_by_build_and_flavor() {
        let k = parse_kernel_packages(RPM, "7.3.10-1.cachyos1.fc45.x86_64", Some("/boot/vmlinuz-6.17.4-300.fc45.x86_64"));
        assert_eq!(k.iter().map(|e| e.version.as_str()).collect::<Vec<_>>(), ["7.3.10-1.cachyos1.fc45.x86_64", "6.17.4-300.fc45.x86_64", "6.9.1-200.fc45.x86_64"], "6.17 sorts above 6.9");
        assert!(k[0].is_running && !k[0].is_default && k[0].flavor == "kernel-cachyos");
        assert!(k[1].is_default && !k[1].is_running);
        assert_eq!(k[0].packages.len(), 2, "cachyos build owns only its own packages");
        assert_eq!(k[1].packages.len(), 4, "headers/tools excluded, modules-core included: {:?}", k[1].packages);
        assert!(k[1].packages.iter().all(|p| !p.contains("headers") && !p.contains("tools") && !p.contains("cachyos")));
    }

    #[test]
    fn removal_guards_and_command() {
        let k = parse_kernel_packages(RPM, "7.3.10-1.cachyos1.fc45.x86_64", None);
        assert!(removal_block_reason(&k[0], 3).is_some(), "running kernel is locked");
        assert!(removal_block_reason(&k[1], 3).is_none());
        assert!(removal_block_reason(&k[1], 1).is_some());
        let c = cmd_remove(&k[2]);
        assert!(c.pkexec && c.argv.iter().all(|a| !a.contains('*')));
        assert!(c.argv.contains(&"kernel-core-6.9.1-200.fc45.x86_64".to_string()));
    }

    #[test]
    fn applying_a_later_default_sets_the_badge() {
        let mut r = Report { kernels: parse_kernel_packages(RPM, "7.3.10-1.cachyos1.fc45.x86_64", None), ..Default::default() };
        assert!(r.kernels.iter().all(|k| !k.is_default));
        r.apply_default("/boot/vmlinuz-6.9.1-200.fc45.x86_64".into());
        assert_eq!(r.kernels.iter().filter(|k| k.is_default).map(|k| k.version.as_str()).collect::<Vec<_>>(), ["6.9.1-200.fc45.x86_64"]);
    }

    #[test]
    fn default_matching_and_limit() {
        assert!(is_default_entry(Some("abc123-6.9.1-200.fc45.x86_64"), "6.9.1-200.fc45.x86_64"));
        assert!(is_default_entry(Some("/boot/vmlinuz-6.9.1-200.fc45.x86_64"), "6.9.1-200.fc45.x86_64"));
        assert!(!is_default_entry(Some("/boot/vmlinuz-6.9.1-200.fc45.x86_64"), "6.9.1-20"));
        assert!(!is_default_entry(None, "x"));
        assert_eq!(installonly_limit_from("[main]\ninstallonly_limit=5\n"), 5);
        assert_eq!(installonly_limit_from("[main]\n"), 3);
    }

    #[test]
    fn set_default_passes_version_as_argument_only() {
        let c = cmd_set_default("6.9.1-200.fc45.x86_64; rm -rf /");
        assert!(c.pkexec && c.argv[1] == "-c" && !c.argv[2].contains("rm -rf"));
        assert_eq!(c.argv.last().unwrap(), "6.9.1-200.fc45.x86_64; rm -rf /");
    }
}

//! Installed software inventory (port of `syzygy.core.installed`): RPMs, Flatpak apps,
//! user-installed filter, protected / running-kernel lock reasons, and filtering.

use crate::cmd::{dnf_bin, run, Cmd};
use crate::glob::fnmatch;
use crate::models::{Package, Source};
use std::collections::HashSet;
use std::time::Duration;

const QF: &str = "%{NAME}\t%{VERSION}-%{RELEASE}\t%{ARCH}\t%{SIZE}\t%{VENDOR}\t%{SUMMARY}\n";

pub fn human_size(bytes: u64) -> String {
    let mut v = bytes as f64;
    for unit in ["B", "KiB", "MiB"] {
        if v < 1024.0 { return if unit == "B" { format!("{bytes} B") } else { format!("{v:.1} {unit}") }; }
        v /= 1024.0;
    }
    format!("{v:.1} GiB")
}

pub fn list_rpms() -> Vec<Package> {
    let terra = std::thread::spawn(terra_installed_names);
    let mut pkgs = parse_rpm_inventory(&run(&["rpm", "-qa", "--qf", QF], Duration::from_secs(60)).stdout);
    let terra = terra.join().unwrap_or_default();
    for p in pkgs.iter_mut().filter(|p| terra.contains(&p.name)) { p.source = Source::Terra; }
    pkgs
}

/// Installed packages that came from a Terra repo (`rpm -qa` doesn't record the repo).
pub fn terra_installed_names() -> HashSet<String> {
    let o = run(&[dnf_bin(), "repoquery", "--installed", "--qf", "%{name}\t%{from_repo}\n"], Duration::from_secs(30));
    parse_from_repo(&o.stdout)
}

pub fn parse_from_repo(output: &str) -> HashSet<String> {
    output.lines().filter_map(|l| l.split_once('\t')).filter(|(_, r)| crate::terra::is_terra_repo(r)).map(|(n, _)| n.trim().to_string()).collect()
}

pub fn parse_rpm_inventory(output: &str) -> Vec<Package> {
    output
        .lines()
        .filter_map(|line| {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() < 6 || p[0] == "gpg-pubkey" { return None; }
            let mut pkg = Package::new(p[0], p[1], if p[4].starts_with("Fedora Copr") { Source::Copr } else { Source::Dnf });
            pkg.arch = p[2].into();
            pkg.size = p[3].parse::<u64>().ok().map(human_size);
            pkg.summary = p[5].trim().into();
            pkg.installed = true;
            Some(pkg)
        })
        .collect()
}

/// Size sort key in bytes; the display string is lossy so remember it separately when needed.
pub fn size_bytes(p: &Package) -> u64 {
    let Some(s) = &p.size else { return 0 };
    let mut it = s.split_whitespace();
    let (Some(n), Some(u)) = (it.next().and_then(|n| n.parse::<f64>().ok()), it.next()) else { return 0 };
    (n * match u { "KiB" => 1024.0, "MiB" => 1048576.0, "GiB" => 1073741824.0, _ => 1.0 }) as u64
}

pub fn list_flatpak_apps() -> Vec<Package> {
    crate::flatpak::list_installed_apps()
        .into_iter()
        .map(|e| {
            let mut p = Package::new(if e.name.is_empty() { &e.application } else { &e.name }, &e.version, Source::Flatpak);
            p.installed = true;
            p.repo = e.origin;
            p.arch = e.arch;
            p.size = if e.size.is_empty() { None } else { Some(e.size) };
            p.branch = Some(e.branch);
            p.installation = e.installation;
            p.app_id = Some(e.application);
            p
        })
        .collect()
}

pub fn user_installed_names() -> HashSet<String> {
    let bin = dnf_bin();
    for extra in [Some("-C"), None] {
        let mut argv = vec![bin, "repoquery"];
        argv.extend(extra);
        argv.extend(["--userinstalled", "--qf", "%{name}\n"]);
        let o = run(&argv, Duration::from_secs(30));
        if o.ok && !o.stdout.trim().is_empty() {
            return o.stdout.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        }
    }
    HashSet::new()
}

/// Package-name patterns from `protected.d/*.conf` (one per line, `#` comments).
pub fn protected_patterns() -> Vec<String> {
    let mut out = vec![];
    for dir in ["/etc/dnf/protected.d", "/usr/share/dnf5/protected.d"] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "conf")).collect();
        files.sort();
        for f in files {
            if let Ok(text) = std::fs::read_to_string(f) {
                out.extend(text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from));
            }
        }
    }
    out
}

/// Why a package must not be removed from the UI, if any.
pub fn lock_reason(p: &Package, protected: &[String], running_kernel: &str) -> Option<String> {
    if p.source == Source::Flatpak { return None; }
    if protected.iter().any(|pat| fnmatch(pat, &p.name)) {
        return Some("Protected by the system – removing it could make Fedora unbootable.".into());
    }
    if p.name.starts_with("kernel") && running_kernel == format!("{}.{}", p.version, p.arch) {
        return Some("This is the kernel you are running right now.".into());
    }
    None
}

/// Every whitespace-separated term must appear in name, summary or app id.
pub fn filter_matches(p: &Package, query: &str) -> bool {
    let terms = filter_terms(query);
    terms.iter().all(|t| haystack(p).contains(t.as_str()))
}

/// Lower-cased text a filter is matched against (compute once per package, not per keystroke).
pub fn haystack(p: &Package) -> String {
    format!("{} {} {}", p.name, p.summary, p.app_id.as_deref().unwrap_or("")).to_lowercase()
}

pub fn filter_terms(query: &str) -> Vec<String> { query.split_whitespace().map(str::to_lowercase).collect() }

/// Remove exactly the displayed build (`name-version.arch`) so other versions stay.
pub fn cmd_remove_rpm(p: &Package) -> Cmd {
    Cmd::rpm(&["remove", "-y", &format!("{}-{}.{}", p.name, p.version, p.arch)])
}

pub fn running_kernel() -> String {
    std::fs::read_to_string("/proc/sys/kernel/osrelease").map(|s| s.trim().to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_skips_gpg_and_tags_copr() {
        let out = "gpg-pubkey\t1-2\t(none)\t0\t\tkey\n\
                   htop\t3.3-1.fc45\tx86_64\t2048\tFedora Project\tViewer\n\
                   foo\t1-1\tnoarch\t5242880\tFedora Copr - user/x\tFoo\nshort\n";
        let p = parse_rpm_inventory(out);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].size.as_deref(), Some("2.0 KiB"));
        assert_eq!(p[1].source, Source::Copr);
        assert_eq!(size_bytes(&p[1]), 5 * 1024 * 1024);
        assert_eq!(human_size(12), "12 B");
    }

    #[test]
    fn terra_origin_parsing() {
        let s = parse_from_repo("mangowm\tterra\nhtop\tfedora\nfoo\t@terra-extras\nbar\t@System\n");
        assert_eq!(s.len(), 2);
        assert!(s.contains("mangowm") && s.contains("foo"));
    }

    #[test]
    fn locks() {
        let mut k = Package::new("kernel-core", "6.20.1-1.fc45", Source::Dnf);
        k.arch = "x86_64".into();
        let prot = vec!["systemd".to_string(), "glibc*".to_string()];
        assert!(lock_reason(&k, &prot, "6.20.1-1.fc45.x86_64").unwrap().contains("running"));
        assert!(lock_reason(&k, &prot, "6.19.0-1.fc45.x86_64").is_none());
        let g = Package::new("glibc-common", "2", Source::Dnf);
        assert!(lock_reason(&g, &prot, "").unwrap().contains("Protected"));
        let mut fp = Package::new("systemd", "1", Source::Flatpak);
        fp.app_id = Some("x.y".into());
        assert!(lock_reason(&fp, &prot, "").is_none());
    }

    #[test]
    fn filtering_needs_every_term() {
        let mut p = Package::new("htop", "1", Source::Dnf);
        p.summary = "Interactive process viewer".into();
        assert!(filter_matches(&p, "") && filter_matches(&p, "HTOP viewer"));
        assert!(!filter_matches(&p, "htop editor"));
    }

    #[test]
    fn remove_targets_exact_build() {
        let mut p = Package::new("kernel-core", "6.19.0-1.fc45", Source::Dnf);
        p.arch = "x86_64".into();
        let c = cmd_remove_rpm(&p);
        assert!(c.pkexec);
        assert_eq!(c.argv.last().unwrap(), "kernel-core-6.19.0-1.fc45.x86_64");
    }

    #[test]
    fn filter_uses_lowercase_haystack_and_all_terms() {
        let mut p = Package::new("Firefox", "1", Source::Dnf);
        p.summary = "Web Browser".into();
        assert!(filter_matches(&p, "fire BROWSER") && !filter_matches(&p, "fire chrome") && filter_matches(&p, ""));
        assert_eq!(haystack(&p), "firefox web browser ");
    }
}

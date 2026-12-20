//! Package search: RPM (dnf repoquery) + Flatpak, with de-duplication and ranking
//! (port of `syzygy.core.dnf`). Pure parsing functions are separate so they can be tested.

use crate::cmd::{dnf_bin, run, Cmd};
use crate::models::{Package, Source};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const QF: &str = "%{name}\t%{version}-%{release}\t%{arch}\t%{repoid}\t%{summary}\n";
const NATIVE_ARCHES: [&str; 3] = [std::env::consts::ARCH, "noarch", ""];

// ------------------------------------------------------------------- installed sets
static RPM_CACHE: Mutex<Option<(Instant, HashSet<String>)>> = Mutex::new(None);
static FLATPAK_CACHE: Mutex<Option<(Instant, HashSet<String>)>> = Mutex::new(None);
const TTL: Duration = Duration::from_secs(30);

fn cached(slot: &Mutex<Option<(Instant, HashSet<String>)>>, f: impl FnOnce() -> HashSet<String>) -> HashSet<String> {
    let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, set)) = guard.as_ref() {
        if at.elapsed() < TTL { return set.clone(); }
    }
    let set = f();
    *guard = Some((Instant::now(), set.clone()));
    set
}

fn lines_to_set(s: &str) -> HashSet<String> {
    s.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

pub fn installed_names() -> HashSet<String> {
    cached(&RPM_CACHE, || lines_to_set(&run(&["rpm", "-qa", "--qf", "%{name}\n"], Duration::from_secs(20)).stdout))
}

pub fn installed_flatpak_ids() -> HashSet<String> {
    cached(&FLATPAK_CACHE, || lines_to_set(&run(&["flatpak", "list", "--app", "--columns=application"], Duration::from_secs(15)).stdout))
}

/// Drop cached sets; call after any install/remove.
pub fn invalidate_caches() {
    *RPM_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *FLATPAK_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ------------------------------------------------------------------------- parsing
pub fn source_for_repo(repo: &str) -> Source {
    if crate::terra::is_terra_repo(repo) { Source::Terra }
    else if repo.to_lowercase().contains("copr") { Source::Copr }
    else { Source::Dnf }
}

pub fn parse_qf(output: &str, installed: &HashSet<String>) -> Vec<Package> {
    output
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("Last metadata"))
        .filter_map(|line| {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() < 5 { return None; }
            let name = p[0].trim();
            if name.is_empty() { return None; }
            let repo = p[3].trim();
            let mut pkg = Package::new(name, p[1].trim(), source_for_repo(repo));
            pkg.summary = p[4].trim().into();
            pkg.repo = repo.into();
            pkg.arch = p[2].trim().into();
            pkg.installed = installed.contains(name);
            Some(pkg)
        })
        .collect()
}

pub fn parse_classic_search(output: &str, installed: &HashSet<String>) -> Vec<Package> {
    output
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty() && !l.starts_with("====") && !l.starts_with("Last metadata"))
        .filter_map(|line| {
            let (name_arch, summary) = line.split_once(':')?;
            let name_arch = name_arch.trim();
            if name_arch.is_empty() || name_arch.contains(char::is_whitespace) { return None; }
            let name = name_arch.split('.').next().unwrap_or(name_arch);
            let mut pkg = Package::new(name, "", Source::Dnf);
            pkg.summary = summary.trim().into();
            pkg.installed = installed.contains(name);
            Some(pkg)
        })
        .collect()
}

/// `flatpak search` lists every remote carrying an app (comma separated); prefer Flathub.
pub fn pick_remote(raw: &str) -> String {
    let remotes: Vec<&str> = raw.split(',').map(str::trim).filter(|r| !r.is_empty()).collect();
    if remotes.is_empty() || remotes.contains(&"flathub") { "flathub".into() } else { remotes[0].into() }
}

pub fn parse_flatpak_search(output: &str, installed_ids: &HashSet<String>) -> Vec<Package> {
    output
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.to_lowercase().starts_with("name\t"))
        .filter_map(|line| {
            let p: Vec<&str> = line.split('\t').collect();
            if p.len() < 2 { return None; }
            let app_id = p[1].trim();
            if app_id.is_empty() { return None; }
            let get = |i: usize| p.get(i).map_or("", |s| s.trim());
            let name = if get(0).is_empty() { app_id } else { get(0) };
            let mut pkg = Package::new(name, get(2), Source::Flatpak);
            pkg.summary = get(5).into();
            pkg.repo = pick_remote(get(4));
            pkg.app_id = Some(app_id.into());
            pkg.branch = Some(if get(3).is_empty() { "stable".into() } else { get(3).to_string() });
            pkg.installed = installed_ids.contains(app_id);
            Some(pkg)
        })
        .collect()
}

// --------------------------------------------------------------- dedupe and ranking
fn identity(p: &Package) -> (bool, String) {
    let fp = p.source == Source::Flatpak;
    (fp, if fp { p.app_id.clone().unwrap_or_else(|| p.name.clone()) } else { p.name.clone() })
}

fn preference(p: &Package) -> (bool, bool, bool) {
    (p.installed, NATIVE_ARCHES.contains(&p.arch.as_str()), p.branch.as_deref().unwrap_or("stable") == "stable")
}

/// Collapse multilib / multi-version / multi-branch duplicates, keeping first-seen order;
/// prefers installed > native arch > stable branch.
pub fn dedupe(packages: Vec<Package>) -> Vec<Package> {
    let mut order: Vec<(bool, String)> = Vec::new();
    let mut best: HashMap<(bool, String), Package> = HashMap::new();
    for p in packages {
        let key = identity(&p);
        match best.get(&key) {
            None => { order.push(key.clone()); best.insert(key, p); }
            Some(cur) if preference(&p) > preference(cur) => { best.insert(key, p); }
            _ => {}
        }
    }
    order.into_iter().filter_map(|k| best.remove(&k)).collect()
}

/// Exact name first, then prefix, then substring, then summary-only hits.
pub fn rank(mut packages: Vec<Package>, query: &str) -> Vec<Package> {
    let q = query.trim().to_lowercase();
    let key = |p: &Package| {
        let name = p.name.to_lowercase();
        let app = p.app_id.clone().unwrap_or_default().to_lowercase();
        let tier = if name == q || app.rsplit('.').next() == Some(q.as_str()) { 0 }
            else if name.starts_with(&q) { 1 }
            else if name.contains(&q) || app.contains(&q) { 2 } else { 3 };
        (tier, name.chars().count(), name)
    };
    packages.sort_by_key(key);
    packages
}

// ----------------------------------------------------------------------- searching
pub fn search_rpm(query: &str, limit: usize) -> Vec<Package> {
    if query.trim().is_empty() { return vec![]; }
    let bin = dnf_bin();
    let installed = installed_names();
    let out = run(&[bin, "repoquery", &format!("*{query}*"), "--qf", QF], Duration::from_secs(25));
    let packages = if out.stdout.trim().is_empty() {
        parse_classic_search(&run(&[bin, "search", query], Duration::from_secs(25)).stdout, &installed)
    } else {
        parse_qf(&out.stdout, &installed)
    };
    rank(dedupe(packages), query).into_iter().take(limit).collect()
}

pub fn search_flatpak(query: &str, limit: usize) -> Vec<Package> {
    if query.trim().is_empty() { return vec![]; }
    let out = run(&["flatpak", "search", "--columns=name,application,version,branch,remotes,description", query], Duration::from_secs(20));
    let packages = parse_flatpak_search(&out.stdout, &installed_flatpak_ids());
    rank(dedupe(packages), query).into_iter().take(limit).collect()
}

// ----------------------------------------------------------------------- commands
/// Runtime a package needs but doesn't declare. Slim distros (Perihelion) have none of it, so
/// installing Lutris on its own leaves it unable to start (xrandr, certifi) or to unpack its runtime.
pub fn companions(name: &str) -> &'static [&'static str] {
    match name {
        "lutris" => &["xrandr", "python3-certifi", "pciutils", "vulkan-tools", "7zip-standalone"],
        _ => &[],
    }
}

pub fn cmd_install(p: &Package) -> Cmd {
    match p.source {
        Source::Flatpak => crate::flatpak::cmd_install(p.app_id.as_deref().unwrap_or(&p.name), &p.repo),
        _ => {
            let extra = companions(&p.name);
            if extra.is_empty() {
                Cmd::rpm(&["install", "-y", &p.name])
            } else {
                // --skip-unavailable: a missing companion must never block the package itself.
                Cmd::rpm(&["install", "-y", "--skip-unavailable", &p.name]).with(extra.iter().map(|s| s.to_string()))
            }
        }
    }
}

pub fn cmd_remove(p: &Package) -> Cmd {
    match p.source {
        Source::Flatpak => crate::flatpak::cmd_uninstall(p.app_id.as_deref().unwrap_or(&p.name), p.branch.as_deref().unwrap_or(""), &p.arch, &p.installation),
        _ => Cmd::rpm(&["remove", "-y", &p.name]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> HashSet<String> { names.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn qf_parsing_marks_installed_and_copr() {
        let out = "Last metadata expiration check\n\
                   htop\t3.3.0-1.fc45\tx86_64\tfedora\tInteractive process viewer\n\
                   btop\t1.4-1.fc45\tx86_64\tcopr:copr.fedorainfracloud.org:x:y\tResource monitor\n\
                   terra-mangowm\t0.8-1.fc45\tx86_64\tterra\tWM\n\
                   broken line\n";
        let p = parse_qf(out, &set(&["htop"]));
        assert_eq!(p.len(), 3);
        assert_eq!(p[2].source, Source::Terra);
        assert!(p[0].installed && p[0].source == Source::Dnf);
        assert!(!p[1].installed && p[1].source == Source::Copr);
        assert_eq!(p[0].summary, "Interactive process viewer");
    }

    #[test]
    fn classic_search_fallback() {
        let out = "Last metadata expiration check: 0:01:00 ago\n=== Name Matched: htop ===\nhtop.x86_64 : Interactive process viewer\n";
        let p = parse_classic_search(out, &set(&["htop"]));
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].name.as_str(), p[0].installed), ("htop", true));
    }

    #[test]
    fn flatpak_search_and_remote_choice() {
        assert_eq!(pick_remote("fedora, flathub"), "flathub");
        assert_eq!(pick_remote("fedora"), "fedora");
        assert_eq!(pick_remote(""), "flathub");
        let out = "Name\tApplication\nFirefox\torg.mozilla.firefox\t140\tstable\tfedora,flathub\tBrowser\nbad\n";
        let p = parse_flatpak_search(out, &set(&["org.mozilla.firefox"]));
        assert_eq!(p.len(), 1);
        assert!(p[0].installed && p[0].repo == "flathub" && p[0].source == Source::Flatpak);
    }

    #[test]
    fn dedupe_prefers_installed_then_native_arch() {
        let mut a = Package::new("glibc", "2.40", Source::Dnf); a.arch = "i686".into();
        let mut b = Package::new("glibc", "2.40", Source::Dnf); b.arch = std::env::consts::ARCH.into();
        let mut c = Package::new("other", "1", Source::Dnf);
        let d = dedupe(vec![a, c.clone(), b]);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].name.as_str(), d[0].arch.as_str()), ("glibc", std::env::consts::ARCH));
        c.installed = true;
        let mut old = Package::new("glibc", "1", Source::Dnf); old.arch = "i686".into(); old.installed = true;
        let mut new = Package::new("glibc", "2", Source::Dnf); new.arch = std::env::consts::ARCH.into();
        assert_eq!(dedupe(vec![new, old])[0].arch, "i686"); // installed beats arch
    }

    #[test]
    fn ranking_tiers() {
        let mk = |n: &str| Package::new(n, "1", Source::Dnf);
        let r = rank(vec![mk("xhtop-tools"), mk("htop-doc"), mk("htop"), mk("libhtop")], "htop");
        let names: Vec<_> = r.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["htop", "htop-doc", "libhtop", "xhtop-tools"]);
        let mut fp = Package::new("Some App", "", Source::Flatpak);
        fp.app_id = Some("org.example.htop".into());
        assert_eq!(rank(vec![mk("zzz-htop"), fp], "htop")[0].name, "Some App");
    }

    #[test]
    fn commands_follow_the_pkexec_rule() {
        let rpm = cmd_install(&Package::new("htop", "1", Source::Dnf));
        assert!(rpm.pkexec && rpm.argv[1..] == ["install", "-y", "htop"]);
        let lutris = cmd_install(&Package::new("lutris", "1", Source::Dnf));
        for dep in ["lutris", "xrandr", "python3-certifi", "pciutils", "7zip-standalone", "--skip-unavailable"] {
            assert!(lutris.argv.contains(&dep.to_string()), "{dep}");
        }
        let mut fp = Package::new("Firefox", "", Source::Flatpak);
        fp.app_id = Some("org.mozilla.firefox".into());
        fp.repo = "flathub".into();
        assert!(!cmd_install(&fp).pkexec);
        assert!(!cmd_remove(&fp).pkexec);
    }
}

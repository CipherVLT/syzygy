//! Does the desktop already blur Syzygy's window? Port of `syzygy.core.desktop_blur`.
//!
//! A Wayland client cannot blur what is behind it – only the compositor can – so the *Auto*
//! backdrop asks here first. `blur` is a tri-state: `Some(true)`, `Some(false)` or `None`
//! (unknown, treated as "no blur"). Everything goes through [`Host`] so it is testable.

use regex::Regex;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const APP_ID: &str = "syzygy";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlurReport {
    pub blur: Option<bool>,
    pub desktop: String,
    pub detail: String,
}

fn report(blur: Option<bool>, desktop: &str, detail: impl Into<String>) -> BlurReport {
    BlurReport { blur, desktop: desktop.into(), detail: detail.into() }
}

/// Everything detection reads from the outside world.
pub trait Host {
    fn env(&self, key: &str) -> Option<String>;
    fn read(&self, path: &Path) -> Option<String>;
    fn run(&self, argv: &[&str]) -> Option<String>;
    fn proc_names(&self) -> HashSet<String>;
}

pub struct RealHost;

impl Host for RealHost {
    fn env(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|v| !v.is_empty())
    }
    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn run(&self, argv: &[&str]) -> Option<String> {
        let mut child = Command::new(argv.first()?)
            .args(&argv[1..])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + Duration::from_millis(800);
        loop {
            match child.try_wait().ok()? {
                Some(status) if status.success() => {
                    let mut out = String::new();
                    child.stdout.take()?.read_to_string(&mut out).ok()?;
                    return Some(out);
                }
                Some(_) => return None,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    return None;
                }
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
    fn proc_names(&self) -> HashSet<String> {
        let mut names = HashSet::new();
        if let Ok(dir) = std::fs::read_dir("/proc") {
            for e in dir.flatten() {
                if e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(c) = std::fs::read_to_string(e.path().join("comm")) {
                        names.insert(c.trim().to_string());
                    }
                }
            }
        }
        names
    }
}

pub fn identify_desktop(h: &dyn Host) -> String {
    let words = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP", "DESKTOP_SESSION"]
        .iter()
        .filter_map(|k| h.env(k))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let has = |s: &str| words.contains(s);
    if has("mango") {
        "mangowm"
    } else if h.env("HYPRLAND_INSTANCE_SIGNATURE").is_some() || has("hyprland") {
        "hyprland"
    } else if has("kde") || has("plasma") {
        "kde"
    } else if has("gnome") {
        "gnome"
    } else if h.env("NIRI_SOCKET").is_some() || has("niri") {
        "niri"
    } else if h.env("SWAYSOCK").is_some() || has("sway") {
        "sway"
    } else if h.env("WAYLAND_DISPLAY").is_some()
        && h.proc_names().iter().any(|n| matches!(n.as_str(), "mango" | "mangowc" | "mangowm"))
    {
        "mangowm"
    } else {
        ""
    }
    .to_string()
}

// ----------------------------------------------------------------------- mangowm
fn mango_config_files(h: &dyn Host) -> Vec<PathBuf> {
    let home = h.env("HOME").unwrap_or_else(|| "~".into());
    let base = h.env("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| Path::new(&home).join(".config"));
    vec![base.join("mango/config.conf"), PathBuf::from("/etc/mango/config.conf")]
}

fn expand_home(h: &dyn Host, p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => Path::new(&h.env("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(p),
    }
}

/// Ordered `(key, value)` pairs; follows `source=` includes up to three levels.
pub fn parse_mango_config(h: &dyn Host, path: &Path, depth: u8) -> Vec<(String, String)> {
    let Some(text) = h.read(path) else { return vec![] };
    let mut pairs = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let key = k.trim().to_lowercase();
        // strip trailing "  # comment"
        let value = v.split(" #").next().unwrap_or("").split("\t#").next().unwrap_or("").trim().to_string();
        if key == "source" && depth < 3 {
            pairs.extend(parse_mango_config(h, &expand_home(h, &value), depth + 1));
        } else {
            pairs.push((key, value));
        }
    }
    pairs
}

fn rule_blocks_blur(value: &str) -> bool {
    let mut noblur = false;
    let mut appid = None;
    for part in value.split(',') {
        if let Some((k, v)) = part.split_once(':') {
            match k.trim().to_lowercase().as_str() {
                "noblur" => noblur = v.trim() == "1",
                "appid" => appid = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    match (noblur, appid) {
        (true, Some(id)) => Regex::new(&id).map(|re| re.is_match(APP_ID)).unwrap_or(false),
        _ => false,
    }
}

pub fn detect_mangowm(h: &dyn Host) -> BlurReport {
    for path in mango_config_files(h) {
        let pairs = parse_mango_config(h, &path, 0);
        if pairs.is_empty() {
            continue;
        }
        let blur = pairs.iter().rev().find(|(k, _)| k == "blur").map(|(_, v)| v == "1").unwrap_or(false);
        let shown = path.display();
        if !blur {
            return report(Some(false), "mangowm", format!("mangowm: blur is off (no blur=1 in {shown})"));
        }
        if pairs.iter().any(|(k, v)| k == "windowrule" && rule_blocks_blur(v)) {
            return report(Some(false), "mangowm", format!("mangowm: noblur rule matches '{APP_ID}'"));
        }
        return report(Some(true), "mangowm", format!("mangowm: blur=1 in {shown}"));
    }
    report(Some(false), "mangowm", "mangowm: no config.conf found (blur defaults to off)")
}

// ---------------------------------------------------------------------- hyprland
pub fn detect_hyprland(h: &dyn Host) -> BlurReport {
    let Some(out) = h.run(&["hyprctl", "-j", "getoption", "decoration:blur:enabled"]) else {
        return report(None, "hyprland", "Hyprland: hyprctl unavailable");
    };
    match serde_json::from_str::<serde_json::Value>(&out).ok().and_then(|v| v["int"].as_i64()) {
        Some(n) => report(Some(n == 1), "hyprland", format!("Hyprland: decoration:blur:enabled is {}", if n == 1 { "on" } else { "off" })),
        None => report(None, "hyprland", "Hyprland: could not read decoration:blur:enabled"),
    }
}

pub fn detect_blur(h: &dyn Host) -> BlurReport {
    match identify_desktop(h).as_str() {
        "mangowm" => detect_mangowm(h),
        "hyprland" => detect_hyprland(h),
        "gnome" => report(Some(false), "gnome", "GNOME does not blur ordinary application windows"),
        "kde" => report(None, "kde", "KDE: KWin only blurs windows that request it; unknown"),
        d @ ("sway" | "niri") => report(None, d, format!("{d}: blur state can't be queried; unknown")),
        _ => report(None, "", "Unknown desktop: can't tell whether it blurs windows"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Fake {
        env: HashMap<&'static str, &'static str>,
        files: HashMap<&'static str, &'static str>,
        hypr: Option<&'static str>,
        procs: Vec<&'static str>,
    }
    impl Host for Fake {
        fn env(&self, k: &str) -> Option<String> { self.env.get(k).map(|s| s.to_string()) }
        fn read(&self, p: &Path) -> Option<String> { self.files.get(p.to_str()?).map(|s| s.to_string()) }
        fn run(&self, _: &[&str]) -> Option<String> { self.hypr.map(str::to_string) }
        fn proc_names(&self) -> HashSet<String> { self.procs.iter().map(|s| s.to_string()).collect() }
    }

    const CONF: &str = "/home/u/.config/mango/config.conf";
    fn mango(conf: &'static str) -> Fake {
        let mut f = Fake::default();
        f.env.extend([("XDG_CURRENT_DESKTOP", "mango"), ("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/home/u/.config")]);
        f.files.insert(CONF, conf);
        f
    }

    #[test]
    fn identify() {
        let mut f = Fake::default();
        f.env.insert("XDG_CURRENT_DESKTOP", "mangowc");
        assert_eq!(identify_desktop(&f), "mangowm");
        let mut f = Fake::default();
        f.env.insert("HYPRLAND_INSTANCE_SIGNATURE", "x");
        assert_eq!(identify_desktop(&f), "hyprland");
        let mut f = Fake::default();
        f.env.insert("XDG_CURRENT_DESKTOP", "GNOME");
        assert_eq!(identify_desktop(&f), "gnome");
        assert_eq!(identify_desktop(&Fake::default()), "");
        // bare wlroots session: only the process list gives it away
        let mut f = Fake { procs: vec!["mango", "foot"], ..Default::default() };
        f.env.insert("WAYLAND_DISPLAY", "wayland-0");
        assert_eq!(identify_desktop(&f), "mangowm");
        let f = Fake { procs: vec!["mango"], ..Default::default() };
        assert_eq!(identify_desktop(&f), "");
    }

    #[test]
    fn mango_blur_on_off_and_last_wins() {
        assert_eq!(detect_mangowm(&mango("# fx\nblur=1\nblur_layer=1\n")).blur, Some(true));
        assert_eq!(detect_mangowm(&mango("shadows=1\n")).blur, Some(false));
        assert_eq!(detect_mangowm(&mango("blur=1\nblur=0  # off\n")).blur, Some(false));
        assert_eq!(detect_mangowm(&mango("blur = 1\n")).blur, Some(true));
    }

    #[test]
    fn mango_noblur_rules() {
        let r = detect_mangowm(&mango("blur=1\nwindowrule=noblur:1,appid:^syzygy$\n"));
        assert_eq!(r.blur, Some(false));
        assert!(r.detail.contains("noblur"));
        assert_eq!(detect_mangowm(&mango("blur=1\nwindowrule=noblur:1,appid:slurp\nwindowrule=noblur:0,appid:syzygy\n")).blur, Some(true));
    }

    #[test]
    fn mango_fallbacks_and_source() {
        let mut f = mango("");
        f.files.clear();
        f.files.insert("/etc/mango/config.conf", "blur=1\n");
        assert_eq!(detect_mangowm(&f).blur, Some(true));
        let mut f = mango("source=/home/u/fx.conf\n");
        f.files.insert("/home/u/fx.conf", "blur=1\n");
        assert_eq!(detect_mangowm(&f).blur, Some(true));
        let mut f = mango("");
        f.files.clear();
        assert_eq!(detect_mangowm(&f).blur, Some(false));
    }

    #[test]
    fn hyprland() {
        let on = Fake { hypr: Some(r#"{"option":"decoration:blur:enabled","int":1}"#), ..Default::default() };
        let off = Fake { hypr: Some(r#"{"int":0}"#), ..Default::default() };
        assert_eq!(detect_hyprland(&on).blur, Some(true));
        assert_eq!(detect_hyprland(&off).blur, Some(false));
        assert_eq!(detect_hyprland(&Fake::default()).blur, None);
        assert_eq!(detect_hyprland(&Fake { hypr: Some("nope"), ..Default::default() }).blur, None);
    }

    #[test]
    fn dispatch_unknowns() {
        let mut f = Fake::default();
        f.env.insert("XDG_CURRENT_DESKTOP", "KDE");
        assert_eq!(detect_blur(&f).blur, None);
        assert_eq!(detect_blur(&Fake::default()).blur, None);
        assert_eq!(detect_blur(&mango("blur=1")).blur, Some(true));
    }
}

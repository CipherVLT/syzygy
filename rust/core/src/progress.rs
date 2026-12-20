//! Step counters in package-manager output: `[3/12] pkg…`, `Installing 2/5…`.
//! Port of `syzygy.core.progress`.

use regex::Regex;
use std::sync::OnceLock;

fn step_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?:Installing|Updating|Removing|Downloading)?\s*\[?(\d{1,5})/(\d{1,5})\]?(?:\s|…|\.|$)")
            .expect("valid regex")
    })
}

pub fn parse_step(line: &str) -> Option<(u32, u32)> {
    let caps = step_re().captures(line)?;
    let done: u32 = caps[1].parse().ok()?;
    let total: u32 = caps[2].parse().ok()?;
    (total > 0 && done <= total).then_some((done, total))
}

fn percent_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d{1,3}(?:\.\d)?)\s?%").expect("valid regex"))
}

/// Last `NN%` in a line (flatpak / dnf download meters), 0–100.
pub fn parse_percent(line: &str) -> Option<f32> {
    percent_re().captures_iter(line).filter_map(|c| c[1].parse::<f32>().ok()).filter(|p| *p <= 100.0).last()
}

/// Turns the output of one or more queued commands into a single, steady 0–1 value: it combines
/// `[n/m]` counters with `NN%` meters, never moves backwards, and `tick()` eases the displayed value
/// towards the target so the bar glides instead of jumping. `None` = no signal yet (show a sweep).
#[derive(Clone, Debug)]
pub struct Progress {
    cmds: u32,
    idx: u32,
    step: Option<(u32, u32)>,
    pct: f32,
    local: f32,
    seen: bool,
    target: f32,
    shown: f32,
}

impl Progress {
    pub fn new(cmds: usize) -> Self {
        Self { cmds: cmds.max(1) as u32, idx: 0, step: None, pct: 0.0, local: 0.0, seen: false, target: 0.0, shown: 0.0 }
    }

    pub fn next_command(&mut self) {
        self.idx = (self.idx + 1).min(self.cmds);
        (self.step, self.pct, self.local) = (None, 0.0, 0.0);
        self.recompute();
    }

    pub fn step(&self) -> Option<(u32, u32)> { self.step }

    pub fn feed(&mut self, line: &str) {
        if let Some(step) = parse_step(line) {
            if self.step.map(|s| s.0) != Some(step.0) { self.pct = 0.0; }
            self.step = Some(step);
            self.seen = true;
        }
        if let Some(p) = parse_percent(line) {
            self.pct = p / 100.0;
            self.seen = true;
        }
        let local = match self.step {
            Some((d, t)) => ((d.saturating_sub(1)) as f32 + self.pct) / t as f32,
            None => self.pct,
        };
        self.local = self.local.max(local.clamp(0.0, 1.0));
        self.recompute();
    }

    fn recompute(&mut self) {
        let t = (self.idx as f32 + self.local) / self.cmds as f32;
        self.target = self.target.max(t.clamp(0.0, 1.0));
    }

    pub fn finish(&mut self) {
        self.seen = true;
        self.target = 1.0;
    }

    /// Advance the eased display value (call every frame).
    pub fn tick(&mut self) { self.tick_dt(1.0 / 30.0); }

    /// Frame-rate independent easing: `dt` seconds since the last call. The glide speed is the
    /// same at 30, 60 or 240 fps (0.14 per 1/30 s).
    pub fn tick_dt(&mut self, dt: f32) {
        let d = self.target - self.shown;
        let k = 1.0 - (1.0f32 - 0.14).powf(dt.clamp(0.0, 0.25) * 30.0);
        self.shown = if d.abs() < 0.002 { self.target } else { self.shown + d * k };
    }

    pub fn fraction(&self) -> Option<f32> { self.seen.then_some(self.shown) }
    pub fn target(&self) -> f32 { self.target }
}

pub fn format_elapsed(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    let (m, sec) = (s / 60, s % 60);
    let (h, m) = (m / 60, m % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(parse_step("[3/12] Installing foo-1.2-3.fc45"), Some((3, 12)));
        assert_eq!(parse_step("  [ 3/12]"), None);
        assert_eq!(parse_step("Installing 2/5…"), Some((2, 5)));
        assert_eq!(parse_step("Downloading [7/7] "), Some((7, 7)));
        assert_eq!(parse_step("version 1/2 of something"), None);
        assert_eq!(parse_step("[9/3] odd"), None);
        assert_eq!(parse_step("[0/0]"), None);
        assert_eq!(parse_step(""), None);
    }

    #[test]
    fn percent() {
        assert_eq!(parse_percent("Installing 7/18… ████ 41%  54.2 MB/s"), Some(41.0));
        assert_eq!(parse_percent("100%"), Some(100.0));
        assert_eq!(parse_percent("250% nonsense"), None);
        assert_eq!(parse_percent("no numbers"), None);
    }

    #[test]
    fn progress_is_monotonic_and_combines_steps_with_percent() {
        let mut p = Progress::new(1);
        assert_eq!(p.fraction(), None, "no signal yet → indeterminate");
        p.feed("Installing 2/4… 50%");
        assert!((p.target() - 0.375).abs() < 1e-4, "{}", p.target()); // (1 + .5) / 4
        p.feed("Installing 2/4… 10%");
        assert!((p.target() - 0.375).abs() < 1e-4, "must not move backwards");
        p.feed("Installing 3/4… 0%");
        assert!((p.target() - 0.5).abs() < 1e-4);
        for _ in 0..200 { p.tick(); }
        assert!((p.fraction().unwrap() - 0.5).abs() < 0.003);
        p.finish();
        for _ in 0..200 { p.tick(); }
        assert_eq!(p.fraction(), Some(1.0));
    }

    #[test]
    fn progress_spans_queued_commands() {
        let mut p = Progress::new(2);
        p.feed("[6/12] x");
        assert!((p.target() - 0.2083).abs() < 1e-3); // (5/12)/2
        p.next_command();
        assert!(p.target() >= 0.5);
        p.feed("40%");
        assert!((p.target() - 0.7).abs() < 1e-3);
    }

    #[test]
    fn easing_glides() {
        let mut p = Progress::new(1);
        p.feed("80%");
        p.tick();
        let first = p.fraction().unwrap();
        assert!(first > 0.0 && first < 0.2, "one frame moves a little, not all the way: {first}");
    }

    #[test]
    fn elapsed() {
        assert_eq!(format_elapsed(0.0), "0:00");
        assert_eq!(format_elapsed(75.9), "1:15");
        assert_eq!(format_elapsed(3725.0), "1:02:05");
        assert_eq!(format_elapsed(-4.0), "0:00");
    }

    #[test]
    fn easing_speed_does_not_depend_on_frame_rate() {
        let (mut slow, mut fast) = (Progress::new(1), Progress::new(1));
        slow.target = 1.0; fast.target = 1.0;
        for _ in 0..30 { slow.tick_dt(1.0 / 30.0); }
        for _ in 0..240 { fast.tick_dt(1.0 / 240.0); }
        assert!((slow.shown - fast.shown).abs() < 0.01, "{} vs {}", slow.shown, fast.shown);
    }
}

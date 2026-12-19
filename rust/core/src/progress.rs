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
    fn elapsed() {
        assert_eq!(format_elapsed(0.0), "0:00");
        assert_eq!(format_elapsed(75.9), "1:15");
        assert_eq!(format_elapsed(3725.0), "1:02:05");
        assert_eq!(format_elapsed(-4.0), "0:00");
    }
}

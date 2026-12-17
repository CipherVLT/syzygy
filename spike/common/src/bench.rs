//! Benchmark recorder shared by the UI spikes. Prints ONE json line, which measure.sh collects.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

static START: OnceLock<Instant> = OnceLock::new();

/// Call first thing in `main` so time-to-first-frame includes toolkit start-up.
pub fn mark_start() {
    let _ = START.set(Instant::now());
}

pub struct Bench {
    toolkit: &'static str,
    started: Instant,
    first_frame: Option<Duration>,
    last_frame: Option<Instant>,
    frame_ms: Vec<f64>,
    pub seconds: f64,
}

fn proc_kb(key: &str) -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        })
        .unwrap_or(0.0)
}

impl Bench {
    /// `started` should be the first thing `main` does so time-to-first-frame is honest.
    pub fn new(toolkit: &'static str, seconds: f64) -> Self {
        Self { toolkit, started: *START.get_or_init(Instant::now), first_frame: None, last_frame: None, frame_ms: vec![], seconds }
    }

    /// Call once per rendered frame.
    pub fn frame(&mut self) {
        let now = Instant::now();
        if self.first_frame.is_none() {
            self.first_frame = Some(now - self.started);
        }
        if let Some(prev) = self.last_frame {
            self.frame_ms.push((now - prev).as_secs_f64() * 1000.0);
        }
        self.last_frame = Some(now);
    }

    pub fn elapsed(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn done(&self) -> bool {
        self.first_frame.is_some() && self.elapsed() >= self.seconds
    }

    pub fn report(&self, extra: &str) -> String {
        let mut v = self.frame_ms.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len().max(1);
        let avg = v.iter().sum::<f64>() / n as f64;
        let pct = |p: f64| v.get(((n as f64 * p) as usize).min(n - 1)).copied().unwrap_or(0.0);
        format!(
            "{{\"toolkit\":\"{}\",\"first_frame_ms\":{:.0},\"frames\":{},\"avg_frame_ms\":{:.2},\"p95_frame_ms\":{:.2},\"p99_frame_ms\":{:.2},\"max_frame_ms\":{:.2},\"rss_mb\":{:.1},\"peak_rss_mb\":{:.1}{}}}",
            self.toolkit,
            self.first_frame.map(|d| d.as_secs_f64() * 1000.0).unwrap_or(-1.0),
            self.frame_ms.len() + 1,
            avg,
            pct(0.95),
            pct(0.99),
            v.last().copied().unwrap_or(0.0),
            proc_kb("VmRSS:") / 1024.0,
            proc_kb("VmHWM:") / 1024.0,
            extra,
        )
    }
}

//! Shared activity panel + command streaming: every mutation (install, remove, update) runs
//! through here so progress, output and error text look the same everywhere.

use std::collections::VecDeque;
use std::time::Instant;

use iced::futures::{SinkExt, StreamExt};
use iced::widget::{canvas, column, container, progress_bar, row, scrollable, text, Space};
use iced::{border, Background, Border, Element, Length, Task};
use syzygy_core::cmd::{explain_exit, Cmd};
use syzygy_core::progress::{format_elapsed, Progress};

use crate::icons::{icon, Icon};
use crate::{Msg, State};

#[derive(Clone, Debug)]
pub enum RunEvent { Line(String), Done(Option<i32>), Failed(String) }

/// What a finished run should refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reload { Nothing, Firmware, Everything }

/// Previews and read-only checks change nothing; a firmware metadata refresh only affects the
/// firmware list; everything else may have changed packages, repos, kernels or devices.
pub fn reload_scope(title: &str) -> Reload {
    if title.starts_with("Preview:") || title == "Check package database" { Reload::Nothing }
    else if title == "Refreshing firmware metadata" { Reload::Firmware }
    else { Reload::Everything }
}

pub struct Run {
    pub title: String,
    pub lines: VecDeque<String>,
    pub progress: Progress,
    pub started: Instant,
    pub now: Instant,
    pub outcome: Option<Result<(), String>>,
    queue: VecDeque<Cmd>,
    current: Option<Cmd>,
}

impl Run {
    pub fn start(title: String, cmds: Vec<Cmd>) -> (Self, Task<Msg>) {
        let now = Instant::now();
        let n = cmds.len();
        let mut run = Run { title, lines: VecDeque::new(), progress: Progress::new(n), started: now, now, outcome: None, queue: cmds.into(), current: None };
        let task = run.next_command().unwrap_or_else(Task::none);
        (run, task)
    }

    fn next_command(&mut self) -> Option<Task<Msg>> {
        let cmd = self.queue.pop_front()?;
        self.push(cmd.display());
        syzygy_core::cmd::trace(&format!("start {}", cmd.display()));
        let task = Task::stream(run_stream(cmd.clone())).map(Msg::Run);
        self.current = Some(cmd);
        Some(task)
    }

    /// Per-frame animation step (easing of the bar).
    pub fn tick(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.now).as_secs_f32();
        self.now = now;
        self.progress.tick_dt(dt);
    }

    fn push(&mut self, line: String) {
        self.lines.push_back(line);
        while self.lines.len() > 400 {
            self.lines.pop_front();
        }
    }

    /// Returns (follow-up task, whole run finished successfully).
    pub fn handle(&mut self, ev: RunEvent) -> (Task<Msg>, bool) {
        match ev {
            RunEvent::Line(l) => {
                self.progress.feed(&l);
                self.push(l);
            }
            RunEvent::Done(code) => {
                let failure = self.current.as_ref().and_then(|c| explain_exit(c, code));
                match failure {
                    Some(why) => self.outcome = Some(Err(why)),
                    None => match self.next_command() {
                        Some(task) => {
                            self.progress.next_command();
                            return (task, false);
                        }
                        None => {
                            self.progress.finish();
                            self.outcome = Some(Ok(()));
                            return (Task::none(), true);
                        }
                    },
                }
            }
            RunEvent::Failed(e) => self.outcome = Some(Err(e)),
        }
        (Task::none(), false)
    }
}

fn read_lines<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    r: R,
    tx: iced::futures::channel::mpsc::UnboundedSender<String>,
) {
    use tokio::io::{AsyncBufReadExt, BufReader};
    tokio::spawn(async move {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        while let Ok(n) = reader.read_until(b'\n', &mut buf).await {
            if n == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            // progress bars redraw with \r: keep the last non-empty segment
            if let Some(last) = text.split(['\r', '\n']).rfind(|s| !s.trim().is_empty()) {
                let _ = tx.unbounded_send(last.trim_end().to_string());
            }
            buf.clear();
        }
    });
}

fn run_stream(cmd: Cmd) -> impl iced::futures::Stream<Item = RunEvent> {
    iced::stream::channel(64, async move |mut out| {
        let argv = cmd.full_argv();
        let spawned = tokio::process::Command::new(&argv[0])
            .args(&argv[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let _ = out.send(RunEvent::Failed(format!("Could not start {}: {e}", argv[0]))).await;
                return;
            }
        };
        let (ltx, mut lrx) = iced::futures::channel::mpsc::unbounded::<String>();
        if let Some(o) = child.stdout.take() { read_lines(o, ltx.clone()); }
        if let Some(e) = child.stderr.take() { read_lines(e, ltx.clone()); }
        drop(ltx);
        while let Some(line) = lrx.next().await {
            let _ = out.send(RunEvent::Line(line)).await;
        }
        let code = child.wait().await.ok().and_then(|s| s.code());
        let _ = out.send(RunEvent::Done(code)).await;
    })
}

/// "Moon eats the stars" progress: a row of dots (stars) and a chomping crescent moon that sweeps
/// across and clears them. Known progress puts the moon at that fraction; unknown progress loops
/// the sweep. Drawn fresh every frame (cheap: a few dozen circles).
struct Eater { fraction: Option<f32>, t: f32, moon: iced::Color, stars: iced::Color }

/// Mix toward white so the moon stays distinct from the (same-hue) stars.
fn lighten(c: iced::Color, k: f32) -> iced::Color { iced::Color { r: c.r + (1.0 - c.r) * k, g: c.g + (1.0 - c.g) * k, b: c.b + (1.0 - c.b) * k, a: c.a } }

const EATER_HEIGHT: f32 = 26.0;

impl canvas::Program<Msg> for Eater {
    type State = ();

    fn draw(&self, _: &(), renderer: &iced::Renderer, _: &iced::Theme, bounds: iced::Rectangle, _: iced::mouse::Cursor) -> Vec<canvas::Geometry> {
        use std::f32::consts::TAU;
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let r = h * 0.40;
        let (x0, x1) = (r + 2.0, (w - r - 2.0).max(r + 3.0));
        let progress = self.fraction.unwrap_or_else(|| (self.t / 2.6).fract());
        let mx = x0 + (x1 - x0) * progress.clamp(0.0, 1.0);
        let cy = h / 2.0;

        // Stars: evenly spaced; the ones the moon has passed are gone.
        let gap = 15.0;
        let n = (((w - 2.0 * x0) / gap).floor() as i32).max(1);
        for k in 0..=n {
            let x = x0 + k as f32 * (x1 - x0) / n as f32;
            if x > mx + r * 0.6 {
                let near = ((x - mx) / (r * 3.0)).clamp(0.0, 1.0); // stars about to be eaten twinkle bigger
                let s = 2.6 + (1.0 - near) * 1.2;
                let star = canvas::Path::new(|b| {
                    // 4-point sparkle: long tips on the axes, short inner corners on the diagonals.
                    for i in 0..8 {
                        let ang = i as f32 * TAU / 8.0 - TAU / 4.0;
                        let rad = if i % 2 == 0 { s } else { s * 0.38 };
                        let p = iced::Point::new(x + rad * ang.cos(), cy + rad * ang.sin());
                        if i == 0 { b.move_to(p) } else { b.line_to(p) }
                    }
                    b.close();
                });
                frame.fill(&star, self.stars);
            }
        }

        // Crescent facing right; the bite (offset of the inner circle) opens and closes.
        let chomp = 0.5 + 0.5 * (self.t * TAU * 3.0).sin();
        let (big, small) = (r, r * 0.88);
        let d = big * (0.45 + 0.65 * chomp);
        let x = (d * d + big * big - small * small) / (2.0 * d);
        let y = (big * big - x * x).max(0.0).sqrt();
        let a = y.atan2(x);
        let g = y.atan2(x - d);
        let moon = canvas::Path::new(|b| {
            let steps = 28;
            let pt = |c: f32, rad: f32, ang: f32| iced::Point::new(mx + c + rad * ang.cos(), cy + rad * ang.sin());
            b.move_to(pt(0.0, big, -a));
            for s in 1..=steps { b.line_to(pt(0.0, big, -a - (s as f32 / steps as f32) * (TAU - 2.0 * a))); }
            for s in 0..=steps { b.line_to(pt(d, small, g + (s as f32 / steps as f32) * (TAU - 2.0 * g))); }
            b.close();
        });
        frame.fill(&moon, self.moon);
        // A tiny eye on the crescent's upper horn.
        frame.fill(&canvas::Path::circle(iced::Point::new(mx - big * 0.28, cy - big * 0.38), (r * 0.11).max(1.0)), iced::Color { a: 0.85, ..iced::Color::BLACK });
        vec![frame.into_geometry()]
    }
}

impl State {
    /// Running: the moon-and-stars bar. Finished: a solid bar (green for success, red for failure).
    fn bar<'a>(&self, fraction: Option<f32>, t: f32, tint: iced::Color, track: iced::Color, running: bool) -> Element<'a, Msg> {
        if running {
            return canvas(Eater { fraction, t, moon: lighten(tint, 0.28), stars: tint }).width(Length::Fill).height(EATER_HEIGHT).into();
        }
        progress_bar(0.0..=1.0, 1.0)
            .girth(8)
            .style(move |_| progress_bar::Style { background: Background::Color(track), bar: Background::Color(tint), border: border::rounded(4) })
            .into()
    }

    /// Progress / downloads area: step counter or sweeping bar, elapsed time, live output.
    pub fn activity<'a>(&self, run: &'a Run) -> Element<'a, Msg> {
        let elapsed = format_elapsed(run.now.duration_since(run.started).as_secs_f64());
        let (head, tint, glyph) = match &run.outcome {
            None => (format!("{}  ·  {elapsed}", run.title), self.col("accent"), Icon::Terminal),
            Some(Ok(())) => (format!("Done  ·  {elapsed}"), self.col("success"), Icon::Check),
            Some(Err(e)) => (format!("{e}  ·  {elapsed}"), iced::Color::from_rgb8(0xE5, 0x48, 0x4D), Icon::Close), // a clear red, not the softer theme danger tint
        };
        let t = run.now.duration_since(run.started).as_secs_f32();
        let fraction = match &run.outcome {
            Some(Ok(())) => Some(1.0),
            Some(Err(_)) => run.progress.fraction().or(Some(0.0)),
            None => run.progress.fraction(),
        };
        let step = match (run.progress.step(), fraction) {
            (Some((d, tot)), Some(f)) => format!("step {d} of {tot}  ·  {:.0}%", f * 100.0),
            (None, Some(f)) if run.outcome.is_none() => format!("{:.0}%", f * 100.0),
            _ => String::new(),
        };
        let (track, term_bg, term_fg) = (self.col("border"), self.col("terminal_bg"), self.col("terminal_text"));
        let lines: Vec<Element<'_, Msg>> = run
            .lines
            .iter()
            .rev()
            .take(120)
            .rev()
            .map(|l| text(l.as_str()).size(12).font(iced::Font::MONOSPACE).color(term_fg).into())
            .collect();

        let mut head_row = row![
            icon(glyph, 14.0, tint),
            text(head).size(13).color(if run.outcome.is_none() { self.col("text") } else { tint }),
            Space::new().width(Length::Fill),
            text(step).size(12).color(self.col("muted")),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if run.outcome.is_some() {
            head_row = head_row.push(self.chip(Icon::Close, "Dismiss", Msg::DismissRun));
        }

        let (surface, bd) = (self.col("surface"), self.col("border"));
        container(
            column![
                head_row,
                self.bar(fraction, t, tint, track, run.outcome.is_none()),
                container(scrollable(column(lines).spacing(1)).anchor_bottom().height(150))
                    .padding(8)
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(term_bg)),
                        border: Border { radius: 8.0.into(), ..Default::default() },
                        ..Default::default()
                    }),
            ]
            .spacing(8),
        )
        .padding(12)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border { color: bd, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_runs_in_order_and_stops_on_failure() {
        let cmds = vec![Cmd::rpm(&["upgrade", "-y"]), Cmd::flatpak(&["update", "-y"])];
        let (mut run, _t) = Run::start("t".into(), cmds.clone());
        assert!(run.lines[0].contains("pkexec"));
        let (_, ok) = run.handle(RunEvent::Done(Some(0)));
        assert!(!ok && run.outcome.is_none() && run.lines.back().unwrap().starts_with("$ flatpak"));
        let (_, ok) = run.handle(RunEvent::Done(Some(0)));
        assert!(ok && run.outcome == Some(Ok(())));

        let (mut run, _t) = Run::start("t".into(), cmds);
        let (_, ok) = run.handle(RunEvent::Done(Some(126)));
        assert!(!ok);
        assert_eq!(run.outcome, Some(Err("Authentication was dismissed".into())));
        assert_eq!(run.lines.len(), 1, "second command must not start after a failure");
    }

    #[test]
    fn only_real_changes_trigger_reloads() {
        assert_eq!(reload_scope("Preview: Remove unused packages"), Reload::Nothing);
        assert_eq!(reload_scope("Check package database"), Reload::Nothing);
        assert_eq!(reload_scope("Refreshing firmware metadata"), Reload::Firmware);
        assert_eq!(reload_scope("Updating firmware"), Reload::Everything);
        assert_eq!(reload_scope("Remove unused packages"), Reload::Everything);
    }

    #[test]
    fn step_counter_is_parsed_from_output() {
        let (mut run, _t) = Run::start("t".into(), vec![Cmd::flatpak(&["update"])]);
        let _ = run.handle(RunEvent::Line("[3/12] Installing foo".into()));
        assert_eq!(run.progress.step(), Some((3, 12)));
    }
}

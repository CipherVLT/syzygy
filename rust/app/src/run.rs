//! Shared activity panel + command streaming: every mutation (install, remove, update) runs
//! through here so progress, output and error text look the same everywhere.

use std::collections::VecDeque;
use std::time::Instant;

use iced::futures::{SinkExt, StreamExt};
use iced::widget::{column, container, progress_bar, row, scrollable, text, Space};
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

impl State {
    /// Determinate bar when progress is known; otherwise a segment gliding back and forth
    /// (ease-in-out, no jump at the ends).
    fn bar<'a>(&self, fraction: Option<f32>, t: f32, tint: iced::Color, track: iced::Color) -> Element<'a, Msg> {
        match fraction {
            Some(f) => progress_bar(0.0..=1.0, f.clamp(0.0, 1.0))
                .girth(8)
                .style(move |_| progress_bar::Style { background: Background::Color(track), bar: Background::Color(tint), border: border::rounded(4) })
                .into(),
            None => {
                const SEG: u16 = 28; // segment width in percent
                let phase = (t / 1.6).fract(); // 1.6 s per sweep
                let tri = if phase < 0.5 { phase * 2.0 } else { 2.0 - phase * 2.0 };
                let eased = tri * tri * (3.0 - 2.0 * tri); // smoothstep
                let left = (eased * (100 - SEG) as f32).round() as u16;
                container(row![
                    Space::new().width(Length::FillPortion(left.max(1))),
                    container(Space::new()).width(Length::FillPortion(SEG)).height(8).style(move |_| container::Style {
                        background: Some(Background::Color(tint)),
                        border: border::rounded(4),
                        ..Default::default()
                    }),
                    Space::new().width(Length::FillPortion((100 - SEG - left).max(1))),
                ])
                .width(Length::Fill)
                .height(8)
                .style(move |_| container::Style { background: Some(Background::Color(track)), border: border::rounded(4), ..Default::default() })
                .into()
            }
        }
    }

    /// Progress / downloads area: step counter or sweeping bar, elapsed time, live output.
    pub fn activity<'a>(&self, run: &'a Run) -> Element<'a, Msg> {
        let elapsed = format_elapsed(run.now.duration_since(run.started).as_secs_f64());
        let (head, tint, glyph) = match &run.outcome {
            None => (format!("{}  ·  {elapsed}", run.title), self.col("accent"), Icon::Terminal),
            Some(Ok(())) => (format!("Done  ·  {elapsed}"), self.col("success"), Icon::Check),
            Some(Err(e)) => (format!("{e}  ·  {elapsed}"), self.col("danger"), Icon::Close),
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
            text(head).size(13).color(self.col("text")),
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
                self.bar(fraction, t, tint, track),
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

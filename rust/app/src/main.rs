//! Syzygy (Rust UI, preview): the Updates tab on iced, themed from `tokens.toml`.
//!
//! Glass is always on: the window is created translucent, and `syzygy-core` decides from the
//! desktop (mangowm `blur=`, Hyprland, …) whether the compositor blurs it or whether to use a
//! near-opaque tint instead – never both. Other tabs are still in the Python app.

mod icons;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use iced::futures::{SinkExt, StreamExt};
use iced::widget::{
    button, checkbox, column, container, progress_bar, row, scrollable, text, text_input, tooltip, Space,
};
use iced::{border, time, Background, Border, Color, Element, Length, Subscription, Task, Theme};
use icons::{icon, Icon};
use syzygy_core::design::{parse_color, px, resolve, Effective};
use syzygy_core::desktop_blur::{detect_blur, RealHost};
use syzygy_core::dnf5d::{list_upgrades, Upgrade};
use syzygy_core::progress::{format_elapsed, parse_step};

fn main() -> iced::Result {
    iced::application(State::boot, State::update, State::view)
        .title("Syzygy")
        .window(iced::window::Settings {
            size: iced::Size::new(1180.0, 760.0),
            transparent: true, // glass is always on; see module docs
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "syzygy".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .subscription(State::subscription)
        .theme(State::theme)
        .style(|s: &State, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: s.col("text") })
        .run()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab { Search, Installed, Updates, Flatpak, Maintenance, Repos, Kernels, Devices, Fpm, Tweaks }

const TABS: [(Tab, &str, Icon); 10] = [
    (Tab::Search, "Search", Icon::Search),
    (Tab::Installed, "Installed", Icon::Installed),
    (Tab::Updates, "Updates", Icon::Updates),
    (Tab::Flatpak, "Flatpak", Icon::Flatpak),
    (Tab::Maintenance, "Maintenance", Icon::Maintenance),
    (Tab::Repos, "Repos", Icon::Repos),
    (Tab::Kernels, "Kernels", Icon::Kernels),
    (Tab::Devices, "Devices", Icon::Devices),
    (Tab::Fpm, "FPM", Icon::Fpm),
    (Tab::Tweaks, "Tweaks", Icon::Tweaks),
];

#[derive(Clone, Debug)]
enum RunEvent { Line(String), Done(Option<i32>), Failed(String) }

#[derive(Clone, Debug)]
enum Msg {
    Select(Tab),
    ToggleScheme,
    Filter(String),
    Refresh,
    Loaded(Result<Vec<Upgrade>, String>),
    Toggle(String, bool),
    SelectAll(bool),
    RunUpdate,
    Run(RunEvent),
    DismissRun,
    Tick(Instant),
}

enum Load { Loading, Ready, Failed(String) }

struct Run {
    title: String,
    lines: VecDeque<String>,
    step: Option<(u32, u32)>,
    started: Instant,
    now: Instant,
    outcome: Option<Result<(), String>>,
}

struct State {
    tab: Tab,
    eff: Effective,
    tok: BTreeMap<String, String>,
    load: Load,
    items: Vec<Upgrade>,
    selected: HashSet<String>,
    filter: String,
    run: Option<Run>,
}

// ------------------------------------------------------------------------ settings
fn config_file() -> std::path::PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME").map(Into::into).unwrap_or_else(|_| {
        std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".config")
    });
    base.join("syzygy-next/scheme")
}

fn load_scheme() -> String {
    std::env::var("SYZYGY_SCHEME").ok().filter(|s| s == "light" || s == "dark").unwrap_or_else(|| {
        match std::fs::read_to_string(config_file()).ok().as_deref().map(str::trim) {
            Some("light") => "light".into(),
            _ => "dark".into(),
        }
    })
}

fn which(bin: &str) -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| std::path::Path::new(d).join(bin).exists())
}

fn human(bytes: u64) -> String {
    const U: [&str; 4] = ["B", "KB", "MB", "GB"];
    let (mut v, mut i) = (bytes as f64, 0);
    while v >= 1024.0 && i < 3 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{bytes} B") } else { format!("{v:.1} {}", U[i]) }
}

// -------------------------------------------------------------------------- logic
impl State {
    fn boot() -> (Self, Task<Msg>) {
        let backdrop = match std::env::var("SYZYGY_BACKDROP").as_deref() {
            Ok("compositor") => "compositor",
            Ok("none") => "none",
            _ => if detect_blur(&RealHost).blur == Some(true) { "compositor" } else { "none" },
        };
        let eff = Effective::new(&load_scheme(), "translucent", backdrop);
        let s = Self {
            tab: Tab::Updates,
            tok: resolve(&eff),
            eff,
            load: Load::Loading,
            items: vec![],
            selected: HashSet::new(),
            filter: String::new(),
            run: None,
        };
        (s, Task::done(Msg::Refresh))
    }

    fn col(&self, key: &str) -> Color {
        let c = parse_color(&self.tok[key]).unwrap_or_else(|| panic!("colour token {key}"));
        Color::from_rgba8(c.r, c.g, c.b, c.a)
    }

    fn theme(&self) -> Theme {
        Theme::custom(
            "syzygy".to_string(),
            iced::theme::Palette {
                background: self.col("window_bg"),
                text: self.col("text"),
                primary: self.col("accent"),
                success: self.col("success"),
                warning: self.col("warning"),
                danger: self.col("danger"),
            },
        )
    }

    fn visible(&self) -> impl Iterator<Item = &Upgrade> {
        let f = self.filter.to_lowercase();
        self.items.iter().filter(move |u| f.is_empty() || u.name.to_lowercase().contains(&f))
    }

    fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.outcome.is_none())
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Select(t) => self.tab = t,
            Msg::ToggleScheme => {
                let scheme = if self.eff.dark() { "light" } else { "dark" };
                self.eff.scheme = scheme.into();
                self.tok = resolve(&self.eff);
                let path = config_file();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(path, scheme);
            }
            Msg::Filter(f) => self.filter = f,
            Msg::Refresh => {
                self.load = Load::Loading;
                return Task::perform(
                    async { tokio::task::spawn_blocking(list_upgrades).await.unwrap_or_else(|e| Err(e.to_string())) },
                    Msg::Loaded,
                );
            }
            Msg::Loaded(Ok(items)) => {
                self.selected.retain(|n| items.iter().any(|u| &u.name == n));
                self.items = items;
                self.load = Load::Ready;
            }
            Msg::Loaded(Err(e)) => self.load = Load::Failed(e),
            Msg::Toggle(name, on) => {
                if on { self.selected.insert(name); } else { self.selected.remove(&name); }
            }
            Msg::SelectAll(on) => {
                self.selected = if on { self.visible().map(|u| u.name.clone()).collect() } else { HashSet::new() };
            }
            Msg::RunUpdate if !self.running() && !self.items.is_empty() => {
                let manager = if which("dnf5") { "dnf5" } else { "dnf" };
                let mut args = vec![manager.to_string(), "-y".into(), "upgrade".into()];
                let n = self.selected.len();
                args.extend(self.selected.iter().cloned());
                let now = Instant::now();
                self.run = Some(Run {
                    title: if n == 0 { "Updating all packages".into() } else { format!("Updating {n} packages") },
                    lines: VecDeque::new(),
                    step: None,
                    started: now,
                    now,
                    outcome: None,
                });
                return Task::stream(run_stream(args)).map(Msg::Run);
            }
            Msg::RunUpdate => {}
            Msg::Run(ev) => {
                let mut finished_ok = false;
                if let Some(run) = self.run.as_mut() {
                    match ev {
                        RunEvent::Line(l) => {
                            if let Some(step) = parse_step(&l) {
                                run.step = Some(step);
                            }
                            run.lines.push_back(l);
                            while run.lines.len() > 400 {
                                run.lines.pop_front();
                            }
                        }
                        RunEvent::Done(code) => {
                            run.outcome = Some(match code {
                                Some(0) => Ok(()),
                                Some(126) => Err("Authentication was dismissed".into()),
                                Some(127) => Err("Not authorized, or the package manager wasn't found".into()),
                                Some(c) => Err(format!("The package manager exited with code {c}")),
                                None => Err("The package manager was stopped by a signal".into()),
                            });
                            finished_ok = matches!(run.outcome, Some(Ok(())));
                        }
                        RunEvent::Failed(e) => run.outcome = Some(Err(e)),
                    }
                }
                if finished_ok {
                    self.selected.clear();
                    return Task::done(Msg::Refresh);
                }
            }
            Msg::DismissRun => {
                if !self.running() {
                    self.run = None;
                }
            }
            Msg::Tick(now) => {
                if let Some(r) = self.run.as_mut() {
                    r.now = now;
                }
            }
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        if self.running() {
            time::every(Duration::from_millis(100)).map(Msg::Tick)
        } else {
            Subscription::none()
        }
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

fn run_stream(args: Vec<String>) -> impl iced::futures::Stream<Item = RunEvent> {
    iced::stream::channel(64, async move |mut out| {
        let spawned = tokio::process::Command::new("pkexec")
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let _ = out.send(RunEvent::Failed(format!("Could not start pkexec: {e}"))).await;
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

// --------------------------------------------------------------------------- view
impl State {
    fn view(&self) -> Element<'_, Msg> {
        let (bg, bd) = (self.col("window_bg"), self.col("root_border"));
        let radius = px(&self.tok["root_radius"]);

        let body = row![self.sidebar(), self.page()].spacing(12).height(Length::Fill);
        container(column![self.header(), body].spacing(10).padding([10, 14]))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: bd, width: 1.0, radius: radius.into() },
                ..Default::default()
            })
            .into()
    }

    fn header(&self) -> Element<'_, Msg> {
        let title = TABS.iter().find(|t| t.0 == self.tab).map_or("", |t| t.1);
        let glyph = if self.eff.dark() { Icon::Moon } else { Icon::Sun };
        row![
            text("Syzygy").size(18).color(self.col("accent")),
            text(title).size(13).color(self.col("muted")),
            Space::new().width(Length::Fill),
            self.chip(glyph, if self.eff.dark() { "Dark" } else { "Light" }, Msg::ToggleScheme),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into()
    }

    fn chip<'a>(&self, glyph: Icon, label: &str, msg: Msg) -> Element<'a, Msg> {
        let (bg, hover, fg, bd) = (self.col("pill_bg"), self.col("pill_hover"), self.col("subtext"), self.col("border"));
        button(row![icon(glyph, 14.0, fg), text(label.to_string()).size(12)].spacing(6).align_y(iced::Alignment::Center))
            .padding([5, 12])
            .on_press(msg)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Hovered | button::Status::Pressed) { hover } else { bg })),
                text_color: fg,
                border: Border { color: bd, width: 1.0, radius: border::radius(14) },
                ..Default::default()
            })
            .into()
    }

    fn sidebar(&self) -> Element<'_, Msg> {
        let mut col = column![].spacing(4);
        for (tab, label, glyph) in TABS {
            let on = tab == self.tab;
            let (accent, accent_text, hover, text_c) =
                (self.col("accent"), self.col("accent_text"), self.col("pill_hover"), self.col("text"));
            let fg = if on { accent_text } else { text_c };
            col = col.push(
                button(row![icon(glyph, 16.0, fg), text(label).size(13)].spacing(10).align_y(iced::Alignment::Center))
                    .width(Length::Fill)
                    .padding([7, 12])
                    .on_press(Msg::Select(tab))
                    .style(move |_, st| button::Style {
                        background: if on {
                            Some(Background::Color(accent))
                        } else if matches!(st, button::Status::Hovered | button::Status::Pressed) {
                            Some(Background::Color(hover))
                        } else {
                            None
                        },
                        text_color: fg,
                        border: Border { radius: border::radius(10), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        let (bg, bd) = (self.col("sidebar_bg"), self.col("border"));
        container(col)
            .padding(8)
            .width(184)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: bd, width: 1.0, radius: 14.0.into() },
                ..Default::default()
            })
            .into()
    }

    fn page(&self) -> Element<'_, Msg> {
        match self.tab {
            Tab::Updates => self.updates_page(),
            other => {
                let name = TABS.iter().find(|t| t.0 == other).map_or("", |t| t.1);
                container(
                    column![
                        text(name).size(18).color(self.col("text")),
                        text("Not ported yet – this tab is still in the Python app.").size(13).color(self.col("muted")),
                    ]
                    .spacing(6),
                )
                .padding(24)
                .width(Length::Fill)
                .into()
            }
        }
    }

    fn updates_page(&self) -> Element<'_, Msg> {
        let (subtext, text_c) = (self.col("subtext"), self.col("text"));
        let total: u64 = self.items.iter().map(|u| u.download_size).sum();
        let status = match &self.load {
            Load::Loading => "Checking for updates…".to_string(),
            Load::Failed(_) => "Couldn't check for updates".to_string(),
            Load::Ready if self.items.is_empty() => "Everything is up to date".to_string(),
            Load::Ready => format!("{} updates · {} to download", self.items.len(), human(total)),
        };
        let n = self.selected.len();
        let go_label = if n == 0 { "Update all".to_string() } else { format!("Update {n} selected") };
        let can_go = !self.items.is_empty() && !self.running();

        let toolbar = row![
            checkbox(n > 0 && n == self.visible().count()).on_toggle(Msg::SelectAll),
            text(status).size(13).color(text_c),
            Space::new().width(Length::Fill),
            text_input("Filter…", &self.filter)
                .on_input(Msg::Filter)
                .width(200)
                .padding([5, 10])
                .size(13)
                .style({
                    let (bg, bd, v, ph, sel) = (self.col("input_bg"), self.col("border"), self.col("text"), self.col("muted"), self.col("selection"));
                    move |_, _| text_input::Style {
                        background: Background::Color(bg),
                        border: Border { color: bd, width: 1.0, radius: border::radius(10) },
                        icon: ph, placeholder: ph, value: v, selection: sel,
                    }
                }),
            self.chip(Icon::Refresh, "Refresh", Msg::Refresh),
            self.primary(&go_label, can_go.then_some(Msg::RunUpdate)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);

        let list: Element<'_, Msg> = match &self.load {
            Load::Failed(e) => text(e.clone()).size(13).color(self.col("danger")).into(),
            _ => {
                let mut col = column![].spacing(4);
                for u in self.visible() {
                    col = col.push(self.update_row(u));
                }
                if self.items.is_empty() && matches!(self.load, Load::Ready) {
                    col = col.push(text("Nothing to update.").size(13).color(subtext));
                }
                scrollable(col.padding([0, 8])).height(Length::Fill).width(Length::Fill).into()
            }
        };
        let mut page = column![toolbar, list].spacing(10).height(Length::Fill);
        if let Some(run) = &self.run {
            page = page.push(self.activity(run));
        }
        page.into()
    }

    fn primary<'a>(&self, label: &str, msg: Option<Msg>) -> Element<'a, Msg> {
        let (accent, hover, fg, dim) = (self.col("accent"), self.col("accent_hover"), self.col("accent_text"), self.col("border_strong"));
        button(text(label.to_string()).size(12))
            .padding([6, 16])
            .on_press_maybe(msg)
            .style(move |_, st| match st {
                button::Status::Disabled => button::Style { background: Some(Background::Color(dim)), text_color: fg, border: Border { radius: border::radius(14), ..Default::default() }, ..Default::default() },
                _ => button::Style {
                    background: Some(Background::Color(if matches!(st, button::Status::Hovered | button::Status::Pressed) { hover } else { accent })),
                    text_color: fg,
                    border: Border { radius: border::radius(14), ..Default::default() },
                    ..Default::default()
                },
            })
            .into()
    }

    /// One dense line per package (≈40 px) instead of a two-line card.
    fn update_row<'a>(&self, u: &'a Upgrade) -> Element<'a, Msg> {
        let (surface, bd, name_c, sub_c, muted) =
            (self.col("surface"), self.col("border"), self.col("text"), self.col("subtext"), self.col("muted"));
        let versions = match &u.old_evr {
            Some(old) => format!("{old}  →  {}", u.new_evr),
            None => u.new_evr.clone(),
        };
        let line = row![
            checkbox(self.selected.contains(&u.name)).on_toggle({
                let n = u.name.clone();
                move |on| Msg::Toggle(n.clone(), on)
            }),
            text(&u.name).size(13).color(name_c).width(Length::FillPortion(3)),
            text(versions).size(12).font(iced::Font::MONOSPACE).color(sub_c).width(Length::FillPortion(4)),
            text(&u.repo).size(11).color(muted).width(Length::FillPortion(2)),
            text(human(u.download_size)).size(11).color(muted).width(72).align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);

        let card = container(line).padding([8, 12]).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border { color: bd, width: 1.0, radius: 10.0.into() },
            ..Default::default()
        });
        let tip = container(text(&u.summary).size(12).color(self.col("text"))).padding([6, 10]).max_width(420).style({
            let (bg, bd) = (self.col("tooltip_bg"), self.col("border_strong"));
            move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: bd, width: 1.0, radius: 8.0.into() },
                ..Default::default()
            }
        });
        tooltip(card, tip, tooltip::Position::Bottom).into()
    }

    /// Progress / downloads area: step counter or sweeping bar, elapsed time, live output.
    fn activity<'a>(&self, run: &'a Run) -> Element<'a, Msg> {
        let elapsed = format_elapsed(run.now.duration_since(run.started).as_secs_f64());
        let (head, tint, glyph) = match &run.outcome {
            None => (format!("{}  ·  {elapsed}", run.title), self.col("accent"), Icon::Terminal),
            Some(Ok(())) => (format!("Done  ·  {elapsed}"), self.col("success"), Icon::Check),
            Some(Err(e)) => (format!("{e}  ·  {elapsed}"), self.col("danger"), Icon::Close),
        };
        let value = match (&run.outcome, run.step) {
            (Some(Ok(())), _) => 1.0,
            (_, Some((d, t))) => d as f32 / t as f32,
            (None, None) => ((run.now.duration_since(run.started).as_secs_f32() * 0.6) % 1.0).max(0.04),
            (Some(Err(_)), None) => 0.0,
        };
        let step = run.step.map(|(d, t)| format!("step {d} of {t}")).unwrap_or_default();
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
                progress_bar(0.0..=1.0, value).girth(4).style(move |_| progress_bar::Style {
                    background: Background::Color(track),
                    bar: Background::Color(tint),
                    border: border::rounded(2),
                }),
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

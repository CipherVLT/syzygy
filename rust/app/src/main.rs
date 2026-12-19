//! Syzygy (Rust UI): iced front-end over `syzygy-core`, themed from `tokens.toml`.
//!
//! Glass is always on: the window is created translucent, and `syzygy-core` decides from the
//! desktop (mangowm `blur=`, Hyprland, …) whether the compositor blurs it or whether to use a
//! near-opaque tint instead – never both.

mod icons;
mod installed;
mod run;
mod search;
mod ui;
mod updates;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use iced::widget::{column, container, row, text, Space};
use iced::{time, Background, Border, Color, Element, Length, Subscription, Task, Theme};
use icons::Icon;
use syzygy_core::cmd::Cmd;
use syzygy_core::design::{parse_color, px, resolve, Effective};
use syzygy_core::desktop_blur::{detect_blur, RealHost};
use syzygy_core::models::Package;
use syzygy_core::updates::UpdateItem;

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
pub enum Tab { Search, Installed, Updates, Flatpak, Maintenance, Repos, Kernels, Devices, Fpm, Tweaks }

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

/// Which backends a list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFilter { All, Rpm, Flatpak }

impl SourceFilter {
    pub fn allows(self, p: &Package) -> bool {
        match self {
            SourceFilter::All => true,
            SourceFilter::Rpm => p.source != syzygy_core::models::Source::Flatpak,
            SourceFilter::Flatpak => p.source == syzygy_core::models::Source::Flatpak,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Select(Tab),
    ToggleScheme,
    // shared run / activity panel
    Run(run::RunEvent),
    DismissRun,
    Tick(Instant),
    /// Install / remove etc. from a package row (remove needs a second click to confirm).
    Act(Package, Action),
    CancelConfirm,
    // search
    SearchInput(String),
    SearchDebounce(u64),
    SearchNow,
    SearchSource(SourceFilter),
    SearchStatus(search::StatusFilter),
    SearchDone(u64, &'static str, Vec<Package>),
    // installed
    InstalledLoaded(installed::Inventory),
    InstalledFilter(String),
    InstalledSource(SourceFilter),
    InstalledUserOnly(bool),
    InstalledMore,
    InstalledReload,
    // updates
    UpdatesFilter(String),
    UpdatesRefresh,
    UpdatesLoaded(Vec<UpdateItem>, Option<String>),
    UpdatesToggle(String, bool),
    UpdatesSelectAll(bool),
    UpdatesRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Install, Remove }

pub struct State {
    pub tab: Tab,
    pub eff: Effective,
    pub tok: BTreeMap<String, String>,
    pub run: Option<run::Run>,
    /// Package key awaiting a second click to confirm a removal.
    pub confirm: Option<String>,
    pub search: search::SearchState,
    pub installed: installed::InstalledState,
    pub updates: updates::UpdatesState,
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

pub fn human(bytes: u64) -> String {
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
            run: None,
            confirm: None,
            search: Default::default(),
            installed: Default::default(),
            updates: Default::default(),
        };
        (s, Task::done(Msg::UpdatesRefresh))
    }

    pub fn col(&self, key: &str) -> Color {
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

    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.outcome.is_none())
    }

    /// Start a sequence of commands in the shared activity panel.
    pub fn start_run(&mut self, title: String, cmds: Vec<Cmd>) -> Task<Msg> {
        if self.running() || cmds.is_empty() { return Task::none(); }
        self.confirm = None;
        let (run, task) = run::Run::start(title, cmds);
        self.run = Some(run);
        task
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Select(t) => {
                self.tab = t;
                self.confirm = None;
                return match t {
                    Tab::Installed if self.installed.needs_load() => self.load_installed(),
                    _ => Task::none(),
                };
            }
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
            Msg::Tick(now) => {
                if let Some(r) = self.run.as_mut() {
                    r.now = now;
                }
            }
            Msg::DismissRun => {
                if !self.running() {
                    self.run = None;
                }
            }
            Msg::CancelConfirm => self.confirm = None,
            Msg::Run(ev) => {
                let (task, finished_ok) = match self.run.as_mut() {
                    Some(r) => r.handle(ev),
                    None => (Task::none(), false),
                };
                if finished_ok {
                    syzygy_core::search::invalidate_caches();
                    self.updates.selected.clear();
                    return Task::batch([task, self.reload_after_change()]);
                }
                return task;
            }
            Msg::Act(pkg, action) => return self.on_action(pkg, action),
            Msg::SearchInput(_) | Msg::SearchDebounce(_) | Msg::SearchNow | Msg::SearchSource(_)
            | Msg::SearchStatus(_) | Msg::SearchDone(..) => return self.update_search(msg),
            Msg::InstalledLoaded(_) | Msg::InstalledFilter(_) | Msg::InstalledSource(_)
            | Msg::InstalledUserOnly(_) | Msg::InstalledMore | Msg::InstalledReload => return self.update_installed(msg),
            Msg::UpdatesFilter(_) | Msg::UpdatesRefresh | Msg::UpdatesLoaded(..) | Msg::UpdatesToggle(..)
            | Msg::UpdatesSelectAll(_) | Msg::UpdatesRun => return self.update_updates(msg),
        }
        Task::none()
    }

    /// After a successful transaction every list that shows package state is stale.
    fn reload_after_change(&mut self) -> Task<Msg> {
        let mut tasks = vec![Task::done(Msg::UpdatesRefresh)];
        if self.installed.loaded { tasks.push(self.load_installed()); }
        if !self.search.query.trim().is_empty() { tasks.push(Task::done(Msg::SearchNow)); }
        Task::batch(tasks)
    }

    fn on_action(&mut self, pkg: Package, action: Action) -> Task<Msg> {
        if self.running() { return Task::none(); }
        let cmd = match action {
            Action::Install => syzygy_core::search::cmd_install(&pkg),
            Action::Remove => {
                if pkg.source == syzygy_core::models::Source::Flatpak {
                    syzygy_core::search::cmd_remove(&pkg)
                } else {
                    syzygy_core::installed::cmd_remove_rpm(&pkg)
                }
            }
        };
        if action == Action::Remove && self.confirm.as_deref() != Some(&pkg.key()) {
            self.confirm = Some(pkg.key());
            return Task::none();
        }
        let title = match action {
            Action::Install => format!("Installing {}", pkg.name),
            Action::Remove => format!("Removing {}", pkg.name),
        };
        self.start_run(title, vec![cmd])
    }

    fn subscription(&self) -> Subscription<Msg> {
        if self.running() {
            time::every(Duration::from_millis(100)).map(Msg::Tick)
        } else {
            Subscription::none()
        }
    }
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

    fn page(&self) -> Element<'_, Msg> {
        let content: Element<'_, Msg> = match self.tab {
            Tab::Search => self.search_page(),
            Tab::Installed => self.installed_page(),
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
        };
        let mut page = column![container(content).height(Length::Fill)].spacing(10).height(Length::Fill).width(Length::Fill);
        if let Some(run) = &self.run {
            page = page.push(self.activity(run));
        }
        page.into()
    }
}

pub fn spacer() -> Space { Space::new().width(Length::Fill) }

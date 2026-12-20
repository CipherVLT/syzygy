//! Syzygy (Rust UI): iced front-end over `syzygy-core`, themed from `tokens.toml`.
//!
//! Glass is always on: the window is created translucent, and `syzygy-core` decides from the
//! desktop (mangowm `blur=`, Hyprland, …) whether the compositor blurs it or whether to use a
//! near-opaque tint instead – never both.

mod flatpak_tab;
mod icons;
mod maintenance_tab;
mod repos_tab;
mod kernels_tab;
mod tweaks_tab;
mod fpm_tab;
mod devices_tab;
mod installed;
mod run;
mod search;
mod ui;
mod updates;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use iced::widget::{column, container, row, Space};
use iced::{time, Background, Border, Color, Element, Length, Subscription, Task, Theme};
use icons::Icon;
use syzygy_core::cmd::Cmd;
use syzygy_core::design::{parse_color, px, resolve, Effective};
use syzygy_core::desktop_blur::{detect_blur, RealHost};
use syzygy_core::models::Package;
use syzygy_core::terra::{self, TerraStatus};
use syzygy_core::updates::UpdateItem;

/// Upper bound for redraws while animating (~240 fps).
const MIN_FRAME: Duration = Duration::from_micros(4_100);

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const COMMIT: &str = env!("SYZYGY_BUILD_COMMIT");

fn main() -> iced::Result {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => { println!("syzygy {VERSION} ({COMMIT})"); return Ok(()); }
        Some("--help" | "-h") => { println!("syzygy {VERSION} – package and system manager for Fedora\n\nUsage: syzygy [--version]"); return Ok(()); }
        _ => {}
    }
    iced::application(State::boot, State::update, State::view)
        .title("Syzygy")
        .window(iced::window::Settings {
            size: iced::Size::new(demo_width(), 760.0),
            transparent: !demo(), // glass is always on; see module docs
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "syzygy".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .subscription(State::subscription)
        .theme(State::theme)
        .style(|s: &State, _| iced::theme::Style {
            // Dev screenshots have no compositor, so paint a stand-in wallpaper behind the glass.
            background_color: if demo() { Color::from_rgb8(0x1c, 0x16, 0x38) } else { Color::TRANSPARENT },
            text_color: s.col("text"),
        })
        .run()
}

/// Developer-only (debug builds): `SYZYGY_DEMO=search|installed|updates[,run]` fills the UI with
/// sample data so screenshots can be taken on a machine without dnf or a compositor.
fn demo_width() -> f32 {
    if demo() { std::env::var("SYZYGY_WIDTH").ok().and_then(|w| w.parse().ok()).unwrap_or(1180.0) } else { 1180.0 }
}

fn demo() -> bool {
    cfg!(debug_assertions) && std::env::var("SYZYGY_DEMO").is_ok()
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
pub enum SourceFilter { All, Rpm, Terra, Flatpak }

impl SourceFilter {
    pub fn allows(self, p: &Package) -> bool {
        match self {
            SourceFilter::All => true,
            SourceFilter::Rpm => p.source != syzygy_core::models::Source::Flatpak,
            SourceFilter::Terra => p.source == syzygy_core::models::Source::Terra,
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
    /// Wakes the redraw loop after a throttled frame (changes no state).
    Wake,
    Resized(iced::Size),
    /// Install / remove etc. from a package row (remove needs a second click to confirm).
    Act(Package, Action),
    CancelConfirm,
    SelectRow(String),
    TerraStatus(TerraStatus),
    TerraEnable,
    Repos(repos_tab::ReposMsg),
    Kernels(kernels_tab::KernelsMsg),
    Tweaks(tweaks_tab::TweaksMsg),
    Fpm(fpm_tab::FpmMsg),
    Dev(devices_tab::DevMsg),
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
    UpdatesLoaded(Vec<UpdateItem>, Option<syzygy_core::updates::Preview>, Option<String>),
    UpdatesRaw,
    InitramfsRegen,
    InitramfsDismiss,
    UpdatesToggle(String, bool),
    UpdatesSelectAll(bool),
    UpdatesRun,
    // flatpak
    FlatpakLoaded(Vec<Package>),
    FlatpakFilter(String),
    FlatpakReload,
    FlatpakUpdateAll,
    FlatpakRepair,
    // maintenance
    MaintStats(syzygy_core::maintenance::Stats),
    MaintFilter(maintenance_tab::CatFilter),
    MaintRun(syzygy_core::maintenance::Key),
    SelfChecked(maintenance_tab::SelfCheck),
    SelfCheck,
    SelfUpdate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action { Install, Remove }

pub struct State {
    pub tab: Tab,
    last_frame: Instant,
    pub eff: Effective,
    pub tok: BTreeMap<String, String>,
    pub run: Option<run::Run>,
    /// Package key awaiting a second click to confirm a removal.
    pub confirm: Option<String>,
    /// Row last clicked (highlighted).
    pub row: Option<String>,
    pub terra: Option<TerraStatus>,
    /// A kernel was installed and the initramfs hasn't been rebuilt yet (survives restarts).
    pub initramfs_pending: bool,
    pub has_dracut: bool,
    pub regen_running: bool,
    /// Window width, used to budget how many characters each row column can show.
    pub win_w: f32,
    pub search: search::SearchState,
    pub installed: installed::InstalledState,
    pub updates: updates::UpdatesState,
    pub flatpak: flatpak_tab::FlatpakState,
    pub maint: maintenance_tab::MaintState,
    pub repos: repos_tab::ReposState,
    pub kernels: kernels_tab::KernelsState,
    pub tweaks: tweaks_tab::TweaksState,
    pub fpm: fpm_tab::FpmState,
    pub devices: devices_tab::DevState,
}

// ------------------------------------------------------------------------ settings
fn config_file() -> std::path::PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME").map(Into::into).unwrap_or_else(|_| {
        std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".config")
    });
    base.join("syzygy/scheme")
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
            row: None,
            terra: None,
            initramfs_pending: syzygy_core::initramfs::pending(),
            has_dracut: syzygy_core::initramfs::dracut_available(),
            regen_running: false,
            last_frame: Instant::now(),
            win_w: demo_width(),
            search: Default::default(),
            installed: Default::default(),
            updates: Default::default(),
            flatpak: Default::default(),
            maint: Default::default(),
            repos: Default::default(),
            kernels: Default::default(),
            tweaks: Default::default(),
            fpm: Default::default(),
            devices: Default::default(),
        };
        let mut s = s;
        if demo() {
            s.seed_demo();
            return (s, Task::none());
        }
        (s, Task::batch([Task::done(Msg::UpdatesRefresh), check_terra()]))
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

    #[cfg(debug_assertions)]
    fn seed_demo(&mut self) {
        use syzygy_core::cmd::Cmd;
        let spec = std::env::var("SYZYGY_DEMO").unwrap_or_default();
        self.tab = match spec.split(',').next().unwrap_or("") { "installed" => Tab::Installed, "updates" => Tab::Updates, "flatpak" => Tab::Flatpak, "maintenance" => Tab::Maintenance, "repos" => Tab::Repos, "kernels" => Tab::Kernels, "tweaks" => Tab::Tweaks, "fpm" => Tab::Fpm, "devices" => Tab::Devices, _ => Tab::Search };
        self.terra = Some(if spec.contains("enabled") { TerraStatus::Enabled } else { TerraStatus::Missing });
        self.search.demo_seed();
        if spec.contains("terra") { self.search.source = SourceFilter::Terra; }
        self.installed.demo_seed();
        self.updates.demo_seed();
        if spec.contains("kernel") { self.initramfs_pending = true; self.has_dracut = true; }
        self.flatpak.demo_seed();
        self.maint.demo_seed();
        self.repos.demo_seed();
        self.kernels.demo_seed();
        self.tweaks.demo_seed();
        self.fpm.demo_seed(&spec);
        self.devices.demo_seed(&spec);
        self.row = Some("rpm:lutris-0.5.22-5.fc45.x86_64".into());
        if spec.contains("run") {
            let (mut run, _t) = run::Run::start("Installing Lutris".into(), vec![Cmd::flatpak(&["install", "-y", "flathub", "net.lutris.Lutris"])]);
            if !spec.contains("indet") { run.progress.feed("Installing 7/18… 41%"); for _ in 0..300 { run.progress.tick(); } }
            run.now = run.started + std::time::Duration::from_millis(700);
            for l in ["Looking for matches…", "Installing 7/18… ████████░░░░░░░ 41%  54.2 MB/s", "Installing runtime org.gnome.Platform//48"] { run.lines.push_back(l.into()); }
            if spec.contains("ok") { run.outcome = Some(Ok(())); }
            if spec.contains("fail") { run.outcome = Some(Err("Installing Lutris failed (exit 1)".into())); }
            self.run = Some(run);
        }
    }
    #[cfg(not(debug_assertions))]
    fn seed_demo(&mut self) {}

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
                    Tab::Flatpak if self.flatpak.needs_load() => self.load_flatpak(),
                    Tab::Maintenance if self.maint.needs_load() => self.load_maintenance(),
                    Tab::Repos if self.repos.needs_load() => self.load_repos(),
                    Tab::Kernels if self.kernels.needs_load() => self.load_kernels(),
                    Tab::Tweaks if self.tweaks.needs_load() => self.load_tweaks(),
                    Tab::Fpm if self.fpm.needs_load() => self.load_fpm(),
                    Tab::Devices if self.devices.needs_load() => self.load_devices(),
                    Tab::Devices => self.scan_firmware(),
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
                // Cap at ~240 fps: on faster displays wait out the rest of the frame budget
                // (Wake keeps the redraw loop alive without touching state).
                let since = now.saturating_duration_since(self.last_frame);
                if since < MIN_FRAME {
                    return Task::perform(tokio::time::sleep(MIN_FRAME - since), |_| Msg::Wake);
                }
                self.last_frame = now;
                if let Some(r) = self.run.as_mut() {
                    r.tick(now);
                }
            }
            Msg::Wake => {}
            Msg::DismissRun => {
                if !self.running() {
                    self.run = None;
                }
            }
            Msg::CancelConfirm => self.confirm = None,
            Msg::Resized(size) => self.win_w = size.width,
            Msg::SelectRow(k) => self.row = Some(k),
            Msg::Repos(r) => return self.update_repos(r),
            Msg::Kernels(k) => return self.update_kernels(k),
            Msg::Tweaks(t) => return self.update_tweaks(t),
            Msg::Fpm(f) => return self.update_fpm(f),
            Msg::Dev(d) => return self.update_devices(d),
            Msg::TerraStatus(st) => self.terra = Some(st),
            Msg::TerraEnable => {
                if let Some(cmd) = self.terra.and_then(terra::cmd_for) {
                    return self.start_run("Enabling the Terra repository".into(), vec![cmd]);
                }
            }
            Msg::Run(ev) => {
                let (task, finished_ok) = match self.run.as_mut() {
                    Some(r) => r.handle(ev),
                    None => (Task::none(), false),
                };
                if self.run.as_ref().is_some_and(|r| matches!(r.outcome, Some(Err(_)))) {
                    self.updates.kernel_in_run = false;
                    self.regen_running = false;
                }
                if finished_ok {
                    if self.updates.kernel_in_run {
                        self.updates.kernel_in_run = false;
                        self.initramfs_pending = true;
                        syzygy_core::initramfs::set_pending(true);
                    }
                    if self.regen_running {
                        self.regen_running = false;
                        self.initramfs_pending = false;
                        syzygy_core::initramfs::set_pending(false);
                    }
                    syzygy_core::search::invalidate_caches();
                    self.updates.selected.clear();
                    let title = self.run.as_ref().map(|r| r.title.clone()).unwrap_or_default();
                    return Task::batch([task, self.reload_after_change(&title)]);
                }
                return task;
            }
            Msg::Act(pkg, action) => return self.on_action(pkg, action),
            Msg::SearchInput(_) | Msg::SearchDebounce(_) | Msg::SearchNow | Msg::SearchSource(_)
            | Msg::SearchStatus(_) | Msg::SearchDone(..) => return self.update_search(msg),
            Msg::InstalledLoaded(_) | Msg::InstalledFilter(_) | Msg::InstalledSource(_)
            | Msg::InstalledUserOnly(_) | Msg::InstalledMore | Msg::InstalledReload => return self.update_installed(msg),
            Msg::UpdatesFilter(_) | Msg::UpdatesRefresh | Msg::UpdatesLoaded(..) | Msg::UpdatesRaw | Msg::UpdatesToggle(..)
            | Msg::UpdatesSelectAll(_) | Msg::UpdatesRun | Msg::InitramfsRegen | Msg::InitramfsDismiss => return self.update_updates(msg),
            Msg::FlatpakLoaded(_) | Msg::FlatpakFilter(_) | Msg::FlatpakReload | Msg::FlatpakUpdateAll
            | Msg::FlatpakRepair => return self.update_flatpak(msg),
            Msg::MaintStats(_) | Msg::MaintFilter(_) | Msg::MaintRun(_) | Msg::SelfChecked(_) | Msg::SelfCheck | Msg::SelfUpdate => return self.update_maintenance(msg),
        }
        Task::none()
    }

    /// After a successful transaction every list that shows package state is stale.
    /// After a successful change: refresh what is on screen now and mark every other tab stale
    /// so it reloads when opened (instead of running dnf/flatpak/fwupd/rpm probes for tabs nobody
    /// is looking at). Read-only runs (previews, checks) change nothing and reload nothing.
    fn reload_after_change(&mut self, title: &str) -> Task<Msg> {
        syzygy_core::cmd::trace(&format!("reload after \"{title}\""));
        match run::reload_scope(title) {
            run::Reload::Nothing => return Task::none(),
            run::Reload::Firmware => return if self.tab == Tab::Devices { Task::done(Msg::Dev(devices_tab::DevMsg::RescanFw)) } else { Task::none() },
            run::Reload::Everything => {}
        }
        let tab = self.tab;
        let mut tasks = vec![Task::done(Msg::UpdatesRefresh), check_terra()];
        macro_rules! stale { ($t:expr, $s:expr, $load:expr) => { if $s.loaded { if tab == $t { tasks.push($load); } else { $s.loaded = false; } } }; }
        stale!(Tab::Installed, self.installed, self.load_installed());
        stale!(Tab::Flatpak, self.flatpak, self.load_flatpak());
        stale!(Tab::Maintenance, self.maint, self.load_maintenance());
        stale!(Tab::Repos, self.repos, self.load_repos());
        stale!(Tab::Kernels, self.kernels, self.load_kernels());
        stale!(Tab::Tweaks, self.tweaks, self.load_tweaks());
        stale!(Tab::Fpm, self.fpm, self.load_fpm());
        stale!(Tab::Devices, self.devices, self.load_devices());
        if tab == Tab::Search && !self.search.query.trim().is_empty() { tasks.push(Task::done(Msg::SearchNow)); }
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
        let resize = iced::window::resize_events().map(|(_, size)| Msg::Resized(size));
        if self.running() {
            // Display-synced: one tick per compositor frame, so animation and redraws follow the
            // monitor's refresh rate (60, 144, 165 …). The slow timer is only a safety net for
            // windows that receive no frame callbacks (e.g. hidden), so elapsed time still moves.
            Subscription::batch([resize, iced::window::frames().map(Msg::Tick), time::every(Duration::from_millis(250)).map(Msg::Tick)])
        } else {
            resize
        }
    }
}

fn check_terra() -> Task<Msg> {
    Task::perform(async { tokio::task::spawn_blocking(terra::status).await.unwrap_or(TerraStatus::Missing) }, Msg::TerraStatus)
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
            Tab::Flatpak => self.flatpak_page(),
            Tab::Maintenance => self.maintenance_page(),
            Tab::Repos => self.repos_page(),
            Tab::Kernels => self.kernels_page(),
            Tab::Tweaks => self.tweaks_page(),
            Tab::Fpm => self.fpm_page(),
            Tab::Devices => self.devices_page(),
        };
        let mut page = column![container(content).height(Length::Fill)].spacing(10).height(Length::Fill).width(Length::Fill);
        if let Some(run) = &self.run {
            page = page.push(self.activity(run));
        }
        page.into()
    }
}

pub fn spacer() -> Space { Space::new().width(Length::Fill) }

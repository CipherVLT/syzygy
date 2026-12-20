//! Maintenance tab: housekeeping cards (cache, autoremove, RPM db, boot images, journal, Flatpak).
//! Every action runs in the shared activity panel; anything destructive asks first, and
//! "remove unused packages" shows a dry run of exactly what would go before it removes anything.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Background, Border, Element, Length, Task};
use syzygy_core::selfupdate::{self, Mode, Status};
use syzygy_core::maintenance::{command, get_stats, preview, Action, Category, Key, Stats, ACTIONS};

use crate::{Msg, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatFilter { All, Only(Category) }

/// Result of looking at GitHub and at the installed file.
#[derive(Clone, Debug, Default)]
pub struct SelfCheck {
    /// Full sha of the newest commit on main (None: offline).
    pub latest: Option<String>,
    /// Commit reported by the binary currently on disk (differs from the running one after an update).
    pub on_disk: Option<String>,
}

pub struct MaintState {
    selfcheck: Option<SelfCheck>,
    self_checking: bool,
    selfinfo: selfupdate::Info,
    pub loaded: bool,
    loading: bool,
    stats: Stats,
    filter: CatFilter,
}

impl Default for MaintState {
    fn default() -> Self { Self { selfcheck: None, self_checking: false, selfinfo: selfupdate::info(crate::VERSION, crate::COMMIT), loaded: false, loading: false, stats: Stats::default(), filter: CatFilter::All } }
}

impl MaintState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    pub fn demo_seed(&mut self) {
        self.stats = Stats { dnf_cache: "412.6 MiB".into(), journal: "96.0 MiB".into(), kernels: 3, grub_cfg: Some(true) };
        if std::env::var("SYZYGY_DEMO").is_ok_and(|d| d.contains("selfupdate")) {
            self.selfinfo.mode = Mode::Installed { updater: "/usr/local/bin/syzygy-self-update".into(), needs_root: true };
            self.selfinfo.commit = "2b3724c".into();
        }
        self.selfcheck = Some(SelfCheck { latest: Some("abcdef0123456789abcdef0123456789abcdef01".into()), on_disk: None });
        self.loaded = true;
    }
}

fn confirm_key(key: Key) -> String { format!("maint:{key:?}") }

impl State {
    pub fn load_maintenance(&mut self) -> Task<Msg> {
        self.maint.loading = true;
        Task::batch([
            Task::perform(async { tokio::task::spawn_blocking(get_stats).await.unwrap_or_default() }, Msg::MaintStats),
            self.check_self_update(),
        ])
    }

    fn check_self_update(&mut self) -> Task<Msg> {
        if self.maint.self_checking || matches!(self.maint.selfinfo.mode, Mode::Dev | Mode::Unmanaged) { return Task::none(); }
        self.maint.self_checking = true;
        let exe = self.maint.selfinfo.exe.clone();
        Task::perform(async move {
            tokio::task::spawn_blocking(move || {
                let o = syzygy_core::cmd::run(&[&exe.to_string_lossy(), "--version"], std::time::Duration::from_secs(5));
                let on_disk = o.stdout.split('(').nth(1).and_then(|s| s.split(')').next()).map(str::to_string);
                SelfCheck { latest: selfupdate::latest_commit(), on_disk }
            }).await.unwrap_or_default()
        }, Msg::SelfChecked)
    }

    pub fn update_maintenance(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::MaintStats(s) => {
                self.maint.stats = s;
                self.maint.loaded = true;
                self.maint.loading = false;
            }
            Msg::MaintFilter(f) => self.maint.filter = f,
            Msg::SelfChecked(c) => { self.maint.selfcheck = Some(c); self.maint.self_checking = false; }
            Msg::SelfCheck => { self.maint.selfcheck = None; return self.check_self_update(); }
            Msg::SelfUpdate => return self.self_update(),
            Msg::MaintRun(key) => return self.maint_run(key),
            _ => {}
        }
        Task::none()
    }

    fn self_update(&mut self) -> Task<Msg> {
        if self.running() { return Task::none(); }
        let Mode::Installed { updater, needs_root } = self.maint.selfinfo.mode.clone() else { return Task::none() };
        if !selfupdate::cargo_available() { return Task::none(); }
        if self.confirm.as_deref() != Some("self:update") { self.confirm = Some("self:update".into()); return Task::none(); }
        self.confirm = None;
        self.start_run("Updating Syzygy".into(), selfupdate::cmds_update(&updater, needs_root))
    }

    fn maint_run(&mut self, key: Key) -> Task<Msg> {
        if self.running() { return Task::none(); }
        let Some(action) = ACTIONS.iter().find(|a| a.key == key) else { return Task::none() };
        let ck = confirm_key(key);
        if action.confirm.is_some() && self.confirm.as_deref() != Some(ck.as_str()) {
            // First click: show a dry run if there is one, then ask.
            let task = match preview(key) {
                Some(cmd) => self.start_run(format!("Preview: {}", action.title), vec![cmd]),
                None => Task::none(),
            };
            self.confirm = Some(ck);
            return task;
        }
        if key == Key::Initramfs { self.regen_running = true; }
        let task = self.start_run(action.title.to_string(), vec![command(key)]);
        if !self.running() { self.regen_running = false; }
        task
    }

    fn maint_meta(&self, a: &Action) -> String {
        let s = &self.maint.stats;
        if !self.maint.loaded { return String::new(); }
        match a.key {
            Key::Clean => format!("Current DNF cache: {}", s.dnf_cache),
            Key::Journal if !s.journal.is_empty() => format!("Journal currently uses {}", s.journal),
            Key::Initramfs if self.initramfs_pending => format!("{} kernel(s) installed · rebuild pending after the last kernel update", s.kernels),
            Key::Initramfs => format!("{} kernel(s) installed", s.kernels),
            Key::Grub if s.grub_cfg == Some(false) => "⚠ /boot/grub2/grub.cfg not found – is this a systemd-boot system?".into(),
            _ => String::new(),
        }
    }

    fn maint_card<'a>(&self, a: &'a Action) -> Element<'a, Msg> {
        let (text_c, muted, accent) = (self.col("text"), self.col("muted"), self.col("accent"));
        let admin = command(a.key).pkexec;
        let idle = !self.running();
        let confirming = self.confirm.as_deref() == Some(confirm_key(a.key).as_str());

        let mut head = row![text(a.title).size(14).color(text_c), crate::spacer(), self.badge(a.category.label(), accent)]
            .spacing(8).align_y(iced::Alignment::Center);
        if admin { head = head.push(self.badge("admin", self.col("warning"))); }

        let mut body = column![head, text(a.description).size(12).color(muted)].spacing(6);
        let meta = self.maint_meta(a);
        if !meta.is_empty() { body = body.push(text(meta).size(11).color(accent)); }

        let actions: Element<'_, Msg> = if confirming {
            column![
                text(a.confirm.unwrap_or("")).size(12).color(self.col("warning")),
                row![
                    self.danger_button("Confirm", idle.then_some(Msg::MaintRun(a.key))),
                    self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext")),
                ].spacing(8),
            ].spacing(6).into()
        } else {
            self.primary(a.button, idle.then_some(Msg::MaintRun(a.key)))
        };
        body = body.push(actions);

        let (surface, bd) = (self.col("surface"), self.col("border"));
        container(body).padding(14).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border { color: bd, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        }).into()
    }

    fn syzygy_card(&self) -> Element<'_, Msg> {
        let s = &self.maint;
        let info = &s.selfinfo;
        let idle = !self.running();
        let (text_c, muted, accent) = (self.col("text"), self.col("muted"), self.col("accent"));
        let latest = s.selfcheck.as_ref().and_then(|c| c.latest.clone());
        let restart = s.selfcheck.as_ref().and_then(|c| c.on_disk.as_deref()).is_some_and(|d| d != info.commit && d != "unknown");
        let status = selfupdate::compare(&info.commit, latest.as_deref());

        let mut head = row![text("Update Syzygy").size(14).color(text_c), crate::spacer(), self.badge("Syzygy", self.col("success"))].spacing(8).align_y(iced::Alignment::Center);
        let badge = match (&info.mode, restart, status, s.selfcheck.is_some()) {
            (Mode::Dev, ..) => Some(("Development build", muted)),
            (_, true, ..) => Some(("Restart to finish", self.col("warning"))),
            (_, _, Status::Available, _) => Some(("Update available", self.col("warning"))),
            (_, _, Status::UpToDate, _) => Some(("Up to date", self.col("success"))),
            (_, _, _, false) => Some(("Checking…", muted)),
            _ => None,
        };
        if let Some((t, c)) = badge { head = head.push(self.badge(t, c)); }
        if matches!(info.mode, Mode::Installed { needs_root: true, .. }) { head = head.push(self.badge("admin", self.col("warning"))); }

        let desc = match &info.mode {
            Mode::Dev => "Running from a development build. Update it with: cd ~/syzygy && git pull && cd rust && cargo run --release -p syzygy-app".to_string(),
            Mode::Unmanaged => "This copy was not installed with the Syzygy installer, so it cannot update itself. Run rust/packaging/install.sh once to enable in-app updates.".to_string(),
            Mode::Installed { .. } => "Downloads the latest version from GitHub, builds it as your user, then installs it. Your settings are kept.".to_string(),
        };
        let mut meta = format!("Installed {} ({})", info.version, info.commit);
        if let Some(l) = &latest { meta += &format!("   ·   latest on {}: {}", selfupdate::REF, &l[..7]); }
        else if s.selfcheck.is_some() && !matches!(info.mode, Mode::Dev | Mode::Unmanaged) { meta += "   ·   couldn't reach GitHub"; }
        let mut body = column![head, text(desc).size(12).color(muted), text(meta).size(11).color(accent)].spacing(6);

        if let Mode::Installed { needs_root, .. } = &info.mode {
            let can_build = selfupdate::cargo_available();
            let actions: Element<'_, Msg> = if self.confirm.as_deref() == Some("self:update") {
                column![
                    text(format!("Download the latest {} from GitHub, build it with cargo (a few minutes, runs as you) and install it{}? Restart Syzygy afterwards.",
                        selfupdate::REF, if *needs_root { " – installing asks for your password" } else { "" })).size(12).color(self.col("warning")),
                    row![self.danger_button("Confirm update", idle.then_some(Msg::SelfUpdate)), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(8),
                ].spacing(6).into()
            } else if !can_build {
                column![self.primary("Update Syzygy", None), text("Building needs Rust: sudo dnf install cargo").size(11).color(self.col("warning"))].spacing(4).into()
            } else {
                row![self.primary("Update Syzygy", (idle && !restart && status != Status::UpToDate).then_some(Msg::SelfUpdate)),
                     self.ghost("Check again", idle.then_some(Msg::SelfCheck), self.col("subtext"))].spacing(8).into()
            };
            body = body.push(actions);
        }
        let (surface, bd) = (self.col("surface"), self.col("border"));
        container(body).padding(14).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border { color: bd, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        }).into()
    }

    pub fn maintenance_page(&self) -> Element<'_, Msg> {
        let s = &self.maint;
        let mut opts: Vec<(CatFilter, &str)> = vec![(CatFilter::All, "All")];
        opts.extend(Category::ALL.iter().map(|c| (CatFilter::Only(*c), c.label())));
        let controls = row![self.segmented(&opts, s.filter, Msg::MaintFilter)].align_y(iced::Alignment::Center);

        let shown: Vec<&Action> = ACTIONS.iter().filter(|a| s.filter == CatFilter::All || s.filter == CatFilter::Only(a.category)).collect();
        let two = self.list_width() >= 720.0;
        let mut grid = column![].spacing(12);
        if s.filter == CatFilter::All { grid = grid.push(self.syzygy_card()); }
        for chunk in shown.chunks(if two { 2 } else { 1 }) {
            let mut r = row![].spacing(12).align_y(iced::Alignment::Start);
            for a in chunk { r = r.push(self.maint_card(a)); }
            if chunk.len() == 1 && two { r = r.push(iced::widget::Space::new().width(Length::Fill)); }
            grid = grid.push(r);
        }

        let status = if s.loading && !s.loaded {
            "Measuring cache and journal size…".to_string()
        } else {
            format!("DNF cache {}{}  ·  {} kernels", s.stats.dnf_cache, if s.stats.journal.is_empty() { String::new() } else { format!("  ·  journal {}", s.stats.journal) }, s.stats.kernels)
        };
        column![
            controls,
            text(status).size(12).color(self.col("muted")),
            scrollable(column![grid, text("Actions marked “admin” ask for your password. Output streams live in the panel below.").size(11).color(self.col("muted"))].spacing(12).padding(iced::Padding { top: 0.0, right: 16.0, bottom: 8.0, left: 4.0 }))
                .height(Length::Fill).width(Length::Fill),
        ].spacing(10).height(Length::Fill).into()
    }
}

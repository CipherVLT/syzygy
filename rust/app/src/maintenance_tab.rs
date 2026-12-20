//! Maintenance tab: housekeeping cards (cache, autoremove, RPM db, boot images, journal, Flatpak).
//! Every action runs in the shared activity panel; anything destructive asks first, and
//! "remove unused packages" shows a dry run of exactly what would go before it removes anything.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Background, Border, Element, Length, Task};
use syzygy_core::maintenance::{command, get_stats, preview, Action, Category, Key, Stats, ACTIONS};

use crate::{Msg, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatFilter { All, Only(Category) }

pub struct MaintState {
    pub loaded: bool,
    loading: bool,
    stats: Stats,
    filter: CatFilter,
}

impl Default for MaintState {
    fn default() -> Self { Self { loaded: false, loading: false, stats: Stats::default(), filter: CatFilter::All } }
}

impl MaintState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    pub fn demo_seed(&mut self) {
        self.stats = Stats { dnf_cache: "412.6 MiB".into(), journal: "96.0 MiB".into(), kernels: 3, grub_cfg: Some(true) };
        self.loaded = true;
    }
}

fn confirm_key(key: Key) -> String { format!("maint:{key:?}") }

impl State {
    pub fn load_maintenance(&mut self) -> Task<Msg> {
        self.maint.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(get_stats).await.unwrap_or_default() }, Msg::MaintStats)
    }

    pub fn update_maintenance(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::MaintStats(s) => {
                self.maint.stats = s;
                self.maint.loaded = true;
                self.maint.loading = false;
            }
            Msg::MaintFilter(f) => self.maint.filter = f,
            Msg::MaintRun(key) => return self.maint_run(key),
            _ => {}
        }
        Task::none()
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

    pub fn maintenance_page(&self) -> Element<'_, Msg> {
        let s = &self.maint;
        let mut opts: Vec<(CatFilter, &str)> = vec![(CatFilter::All, "All")];
        opts.extend(Category::ALL.iter().map(|c| (CatFilter::Only(*c), c.label())));
        let controls = row![self.segmented(&opts, s.filter, Msg::MaintFilter)].align_y(iced::Alignment::Center);

        let shown: Vec<&Action> = ACTIONS.iter().filter(|a| s.filter == CatFilter::All || s.filter == CatFilter::Only(a.category)).collect();
        let two = self.list_width() >= 720.0;
        let mut grid = column![].spacing(12);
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

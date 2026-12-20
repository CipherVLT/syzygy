//! Updates tab: RPM (via the dnf5 daemon, falling back to dnf) + Flatpak updates.

use std::collections::HashSet;

use iced::widget::{checkbox, column, row, scrollable, text};
use iced::{Element, Length, Task};
use syzygy_core::initramfs::{cmd_regenerate_all, is_kernel_package};
use syzygy_core::updates::{check_all, commands, Change, Kind, Preview, UpdateItem};

use crate::icons::Icon;
use crate::{human, Msg, State};

pub enum Load { Loading, Ready, Failed(String) }

pub struct UpdatesState {
    pub load: Load,
    pub items: Vec<UpdateItem>,
    pub selected: HashSet<String>,
    pub filter: String,
    /// RPM side failed but Flatpak worked (or the reverse): shown as a warning.
    pub warning: Option<String>,
    pub preview: Option<Preview>,
    pub show_raw: bool,
    /// The run in progress installs/upgrades a kernel (offer an initramfs rebuild afterwards).
    pub kernel_in_run: bool,
    started: Option<std::time::Instant>,
    pub took: Option<std::time::Duration>,
}

impl Default for UpdatesState {
    fn default() -> Self {
        Self { load: Load::Loading, items: vec![], selected: HashSet::new(), filter: String::new(), warning: None, preview: None, show_raw: false, kernel_in_run: false, started: None, took: None }
    }
}

impl UpdatesState {
    fn visible(&self) -> impl Iterator<Item = &UpdateItem> {
        let f = self.filter.to_lowercase();
        self.items.iter().filter(move |u| f.is_empty() || u.name.to_lowercase().contains(&f) || u.app_id.to_lowercase().contains(&f))
    }
}

impl UpdatesState {
    pub fn demo_seed(&mut self) {
        let mk = |n: &str, o: &str, v: &str, repo: &str, size: u64, kind: Kind| UpdateItem {
            change: Change::Upgrade, kind, name: n.into(), new_version: v.into(), repo: repo.into(), app_id: if kind == Kind::Flatpak { format!("org.x.{n}") } else { String::new() },
            installation: "system".into(), old_version: Some(o.into()), size, summary: "Sample package".into(),
        };
        self.items = vec![
            mk("kernel-core", "6.20.1-1.fc45", "6.20.2-1.fc45", "updates", 74_000_000, Kind::Rpm),
            mk("mesa-dri-drivers", "26.0.1-1.fc45", "26.0.2-1.fc45", "terra-mesa", 12_500_000, Kind::Rpm),
            mk("htop", "3.3.0-1.fc45", "3.4.0-1.fc45", "fedora", 210_000, Kind::Rpm),
            UpdateItem { change: Change::Install, ..mk("kernel-cachyos", "", "7.3.10-1.cachyos1.fc45", "copr:copr.fedorainfracloud.org", 119_000_000, Kind::Rpm) },
            mk("Firefox", "140.0", "141.0", "flathub", 98_000_000, Kind::Flatpak),
        ];
        self.load = Load::Ready;
    }
}

impl State {
    pub fn update_updates(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::UpdatesFilter(f) => self.updates.filter = f,
            Msg::UpdatesRefresh => {
                // Every check refreshes repository metadata first (dnf upgrade --refresh), so the
                // list matches the terminal. The Refresh button and "Update all" both rely on that.
                self.updates.load = Load::Loading;
                self.updates.started = Some(std::time::Instant::now());
                return Task::perform(
                    async { tokio::task::spawn_blocking(check_all).await.unwrap_or_else(|e| (vec![], None, Some(e.to_string()))) },
                    |(items, preview, err)| Msg::UpdatesLoaded(items, preview, err),
                );
            }
            Msg::UpdatesRaw => self.updates.show_raw = !self.updates.show_raw,
            Msg::InitramfsDismiss => {
                self.initramfs_pending = false;
                syzygy_core::initramfs::set_pending(false);
            }
            Msg::InitramfsRegen if !self.running() => {
                self.regen_running = true;
                let task = self.start_run("Rebuilding the initramfs for all kernels".into(), vec![cmd_regenerate_all()]);
                if !self.running() { self.regen_running = false; }
                return task;
            }
            Msg::UpdatesLoaded(items, preview, err) => {
                let u = &mut self.updates;
                u.took = u.started.map(|s| s.elapsed());
                u.preview = preview;
                u.selected.retain(|k| items.iter().any(|i| &i.key() == k && i.change == Change::Upgrade));
                u.load = if items.is_empty() && err.is_some() { Load::Failed(err.clone().unwrap_or_default()) } else { Load::Ready };
                u.warning = if items.is_empty() { None } else { err };
                u.items = items;
            }
            Msg::UpdatesToggle(key, on) => {
                if on { self.updates.selected.insert(key); } else { self.updates.selected.remove(&key); }
            }
            Msg::UpdatesSelectAll(on) => {
                self.updates.selected = if on { self.updates.visible().filter(|i| i.change == Change::Upgrade).map(UpdateItem::key).collect() } else { HashSet::new() };
            }
            Msg::UpdatesRun if !self.running() && !self.updates.items.is_empty() => {
                let u = &self.updates;
                let all = u.selected.is_empty();
                let chosen: Vec<UpdateItem> = u.items.iter().filter(|i| i.change == Change::Upgrade && (all || u.selected.contains(&i.key()))).cloned().collect();
                let title = if all { "Updating all packages".to_string() } else { format!("Updating {} packages", chosen.len()) };
                let kernel = u.items.iter().any(|i| i.kind == Kind::Rpm && is_kernel_package(&i.name)
                    && (all || i.change == Change::Install || u.selected.contains(&i.key())));
                self.updates.kernel_in_run = kernel;
                return self.start_run(title, commands(&chosen, all));
            }
            _ => {}
        }
        Task::none()
    }

    pub fn updates_page(&self) -> Element<'_, Msg> {
        let u = &self.updates;
        let (subtext, text_c, muted) = (self.col("subtext"), self.col("text"), self.col("muted"));
        let total: u64 = u.items.iter().filter(|i| i.change != Change::Remove).map(|i| i.size).sum();
        let reboot = u.items.iter().filter(|i| i.needs_reboot()).count();
        let upgrades = u.items.iter().filter(|i| i.change == Change::Upgrade).count();
        let extra = u.items.iter().filter(|i| i.change == Change::Install).count();
        let removed = u.items.iter().filter(|i| i.change == Change::Remove).count();
        let took = u.took.map(|d| format!(" · checked in {:.1}s", d.as_secs_f32())).unwrap_or_default();
        let status = match &u.load {
            Load::Loading => "Refreshing repository metadata and checking for updates…".to_string(),
            Load::Failed(_) => "Couldn't check for updates".to_string(),
            Load::Ready if u.items.is_empty() => format!("Everything is up to date (metadata refreshed){took}"),
            Load::Ready => {
                let mut s = format!("{upgrades} upgrades");
                if extra > 0 { s += &format!(" · {extra} new packages pulled in"); }
                if removed > 0 { s += &format!(" · {removed} removed"); }
                if total > 0 { s += &format!(" · {} to download", human(total)); }
                if reboot > 0 { s += &format!(" · {reboot} need a reboot"); }
                s + &took
            }
        };
        let status = if !self.show_extra_col() && matches!(u.load, Load::Ready) && !u.items.is_empty() {
            let mut s = format!("{upgrades} upgrades");
            if extra > 0 { s += &format!(" · +{extra} new"); }
            if total > 0 { s += &format!(" · {}", human(total)); }
            s
        } else {
            status
        };
        let n = u.selected.len();
        let go_label = if n == 0 { "Update all".to_string() } else { format!("Update {n} selected") };
        let can_go = u.items.iter().any(|i| i.change == Change::Upgrade) && !self.running() && !matches!(u.load, Load::Loading);

        let wide = self.show_extra_col();
        let status_w = iced::widget::container(text(status).size(13).color(text_c).wrapping(iced::widget::text::Wrapping::None))
            .width(Length::Fill)
            .clip(true);
        let mut toolbar = row![checkbox(n > 0 && n == u.visible().filter(|i| i.change == Change::Upgrade).count()).on_toggle(Msg::UpdatesSelectAll), status_w]
            .spacing(10)
            .align_y(iced::Alignment::Center);
        if wide {
            toolbar = toolbar.push(self.input("Filter…", &u.filter, Msg::UpdatesFilter).width(200));
        }
        let toolbar = toolbar
            .push(self.chip(Icon::Terminal, if wide { "dnf output" } else { "Output" }, Msg::UpdatesRaw))
            .push(self.chip(Icon::Refresh, "Refresh", Msg::UpdatesRefresh))
            .push(self.primary(&go_label, can_go.then_some(Msg::UpdatesRun)));

        let list: Element<'_, Msg> = match &u.load {
            Load::Failed(e) => text(e.clone()).size(13).color(self.col("danger")).into(),
            _ => {
                let mut col = column![].spacing(4);
                if let Some(w) = &u.warning {
                    col = col.push(text(format!("Some sources couldn't be checked: {w}")).size(12).color(self.col("warning")));
                }
                for i in u.visible() {
                    col = col.push(self.update_row(i));
                }
                if u.items.is_empty() && matches!(u.load, Load::Ready) {
                    col = col.push(text("Nothing to update.").size(13).color(subtext));
                }
                scrollable(col.padding([0, 8])).height(Length::Fill).width(Length::Fill).into()
            }
        };
        let _ = muted;
        let mut page = column![toolbar].spacing(10).height(Length::Fill);
        if self.initramfs_pending && self.has_dracut {
            let line = row![
                column![
                    text("Kernel installed – rebuild the initramfs, then reboot").size(13).color(self.col("text")),
                    text("Recommended: rebuilds the boot image for every installed kernel (dracut --regenerate-all). Takes a minute; asks for your password.").size(12).color(self.col("muted")),
                ].spacing(2).width(Length::Fill),
                self.primary("Regenerate initramfs", (!self.running()).then_some(Msg::InitramfsRegen)),
                self.ghost("Dismiss", Some(Msg::InitramfsDismiss), self.col("subtext")),
            ].spacing(10).align_y(iced::Alignment::Center);
            page = page.push(self.card(line));
        } else if matches!(u.load, Load::Ready) && u.items.iter().any(|i| i.kind == Kind::Rpm && is_kernel_package(&i.name)) {
            page = page.push(self.card(
                text("Includes a kernel update – a reboot is required. After it installs you'll be offered an initramfs rebuild.").size(12).color(self.col("warning")),
            ));
        }
        if u.show_raw {
            let raw = u.preview.as_ref().map(|p| p.raw.clone()).unwrap_or_else(|| match &u.load { Load::Failed(e) => e.clone(), _ => "No dnf output yet.".into() });
            let (bg, fg) = (self.col("terminal_bg"), self.col("terminal_text"));
            page = page.push(
                iced::widget::container(scrollable(text(raw).size(11).font(iced::Font::MONOSPACE).color(fg)).height(200).width(Length::Fill))
                    .padding(8).width(Length::Fill)
                    .style(move |_| iced::widget::container::Style { background: Some(iced::Background::Color(bg)), border: iced::Border { radius: 8.0.into(), ..Default::default() }, ..Default::default() }),
            );
        }
        page.push(list).into()
    }

    /// One dense line per update; column widths are budgeted so nothing overlaps.
    fn update_row<'a>(&self, i: &'a UpdateItem) -> Element<'a, Msg> {
        let (name_c, sub_c, muted) = (self.col("text"), self.col("subtext"), self.col("muted"));
        let wide = self.show_extra_col();
        let versions = match (i.old_version.as_ref().filter(|o| !o.is_empty()), wide) {
            (Some(old), true) => format!("{old}  →  {}", i.new_version),
            _ => i.new_version.clone(),
        };
        let (ver_w, repo_w) = if wide { (270.0, 110.0) } else { (150.0, 0.0) };
        let mut badges = 0.0;
        let mut tags: Vec<(&str, iced::Color)> = vec![];
        match i.change {
            Change::Install => tags.push(("new", self.col("success"))),
            Change::Remove => tags.push(("removes", self.col("danger"))),
            Change::Upgrade => {}
        }
        if i.needs_reboot() { tags.push(("reboot", self.col("warning"))); }
        if i.kind == Kind::Flatpak { tags.push(("Flatpak", self.col("accent"))); }
        for (label, _) in &tags { badges += 24.0 + label.len() as f32 * 6.0; }
        let fixed = 16.0 + ver_w + repo_w + 72.0 + 12.0 * if wide { 4.0 } else { 3.0 } + 24.0 + badges;
        let fit = (((self.list_width() - fixed) / 7.4).floor() as usize).clamp(8, 60);

        let mut name = row![text(self.name_text(&i.name, fit)).size(13).color(name_c).wrapping(iced::widget::text::Wrapping::None)].spacing(8).align_y(iced::Alignment::Center);
        for (label, tint) in tags { name = name.push(self.badge(label, tint)); }

        let lead: Element<'_, Msg> = if i.change == Change::Upgrade {
            checkbox(self.updates.selected.contains(&i.key())).on_toggle({
                let k = i.key();
                move |on| Msg::UpdatesToggle(k.clone(), on)
            }).into()
        } else {
            iced::widget::Space::new().width(16).into()
        };
        let ver_max = (ver_w / 7.3) as usize;
        let mut line = row![
            lead,
            iced::widget::container(name).width(Length::Fill).clip(true),
            iced::widget::container(text(crate::ui::ellipsize(&versions, ver_max)).size(12).font(iced::Font::MONOSPACE).color(sub_c).wrapping(iced::widget::text::Wrapping::None)).width(ver_w).clip(true),
        ];
        if wide {
            line = line.push(iced::widget::container(text(i.repo.clone()).size(11).color(muted).wrapping(iced::widget::text::Wrapping::None)).width(repo_w).clip(true));
        }
        let line = line
            .push(text(if i.size > 0 { human(i.size) } else { String::new() }).size(11).color(muted).width(72).align_x(iced::alignment::Horizontal::Right))
            .spacing(12)
            .align_y(iced::Alignment::Center);
        let what = match i.change {
            Change::Install => "installed because an upgrade needs it".to_string(),
            Change::Remove => "would be removed by this upgrade".to_string(),
            Change::Upgrade => i.summary.clone(),
        };
        let vers = match i.old_version.as_ref().filter(|o| !o.is_empty()) {
            Some(old) => format!("{old} → {}", i.new_version),
            None => i.new_version.clone(),
        };
        let tip = format!("{}  {vers}\n{}{}", i.name, if i.repo.is_empty() { String::new() } else { format!("{}\n", i.repo) }, what).trim().to_string();
        self.tip(self.row_card(line, i.key()), &tip)
    }
}

//! Updates tab: RPM (via the dnf5 daemon, falling back to dnf) + Flatpak updates.

use std::collections::HashSet;

use iced::widget::{checkbox, column, row, scrollable, text};
use iced::{Element, Length, Task};
use syzygy_core::updates::{check_all, commands, Kind, UpdateItem};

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
}

impl Default for UpdatesState {
    fn default() -> Self {
        Self { load: Load::Loading, items: vec![], selected: HashSet::new(), filter: String::new(), warning: None }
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
            kind, name: n.into(), new_version: v.into(), repo: repo.into(), app_id: if kind == Kind::Flatpak { format!("org.x.{n}") } else { String::new() },
            installation: "system".into(), old_version: Some(o.into()), size, summary: "Sample package".into(),
        };
        self.items = vec![
            mk("kernel-core", "6.20.1-1.fc45", "6.20.2-1.fc45", "updates", 74_000_000, Kind::Rpm),
            mk("mesa-dri-drivers", "26.0.1-1.fc45", "26.0.2-1.fc45", "terra-mesa", 12_500_000, Kind::Rpm),
            mk("htop", "3.3.0-1.fc45", "3.4.0-1.fc45", "fedora", 210_000, Kind::Rpm),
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
                self.updates.load = Load::Loading;
                return Task::perform(
                    async { tokio::task::spawn_blocking(check_all).await.unwrap_or_else(|e| (vec![], Some(e.to_string()))) },
                    |(items, err)| Msg::UpdatesLoaded(items, err),
                );
            }
            Msg::UpdatesLoaded(items, err) => {
                let u = &mut self.updates;
                u.selected.retain(|k| items.iter().any(|i| &i.key() == k));
                u.load = if items.is_empty() && err.is_some() { Load::Failed(err.clone().unwrap_or_default()) } else { Load::Ready };
                u.warning = if items.is_empty() { None } else { err };
                u.items = items;
            }
            Msg::UpdatesToggle(key, on) => {
                if on { self.updates.selected.insert(key); } else { self.updates.selected.remove(&key); }
            }
            Msg::UpdatesSelectAll(on) => {
                self.updates.selected = if on { self.updates.visible().map(UpdateItem::key).collect() } else { HashSet::new() };
            }
            Msg::UpdatesRun if !self.running() && !self.updates.items.is_empty() => {
                let u = &self.updates;
                let all = u.selected.is_empty();
                let chosen: Vec<UpdateItem> = u.items.iter().filter(|i| all || u.selected.contains(&i.key())).cloned().collect();
                let title = if all { "Updating all packages".to_string() } else { format!("Updating {} packages", chosen.len()) };
                return self.start_run(title, commands(&chosen, all));
            }
            _ => {}
        }
        Task::none()
    }

    pub fn updates_page(&self) -> Element<'_, Msg> {
        let u = &self.updates;
        let (subtext, text_c, muted) = (self.col("subtext"), self.col("text"), self.col("muted"));
        let total: u64 = u.items.iter().map(|i| i.size).sum();
        let reboot = u.items.iter().filter(|i| i.needs_reboot()).count();
        let status = match &u.load {
            Load::Loading => "Checking for updates…".to_string(),
            Load::Failed(_) => "Couldn't check for updates".to_string(),
            Load::Ready if u.items.is_empty() => "Everything is up to date".to_string(),
            Load::Ready => {
                let dl = if total > 0 { format!(" · {} to download", human(total)) } else { String::new() };
                let rb = if reboot > 0 { format!(" · {reboot} need a reboot") } else { String::new() };
                format!("{} updates{dl}{rb}", u.items.len())
            }
        };
        let n = u.selected.len();
        let go_label = if n == 0 { "Update all".to_string() } else { format!("Update {n} selected") };
        let can_go = !u.items.is_empty() && !self.running();

        let toolbar = row![
            checkbox(n > 0 && n == u.visible().count()).on_toggle(Msg::UpdatesSelectAll),
            text(status).size(13).color(text_c),
            crate::spacer(),
            self.input("Filter…", &u.filter, Msg::UpdatesFilter).width(200),
            self.chip(Icon::Refresh, "Refresh", Msg::UpdatesRefresh),
            self.primary(&go_label, can_go.then_some(Msg::UpdatesRun)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);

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
        column![toolbar, list].spacing(10).height(Length::Fill).into()
    }

    /// One dense line per update (≈40 px).
    fn update_row<'a>(&self, i: &'a UpdateItem) -> Element<'a, Msg> {
        let (name_c, sub_c, muted) = (self.col("text"), self.col("subtext"), self.col("muted"));
        let versions = match &i.old_version {
            Some(old) => format!("{old}  →  {}", i.new_version),
            None => i.new_version.clone(),
        };
        let mut name = row![text(self.name_text(&i.name, 40)).size(13).color(name_c)].spacing(8).align_y(iced::Alignment::Center);
        if i.needs_reboot() { name = name.push(self.badge("reboot", self.col("warning"))); }
        if i.kind == Kind::Flatpak { name = name.push(self.badge("Flatpak", self.col("accent"))); }
        let repo = if i.repo.is_empty() { String::new() } else { i.repo.clone() };
        let line = row![
            checkbox(self.updates.selected.contains(&i.key())).on_toggle({
                let k = i.key();
                move |on| Msg::UpdatesToggle(k.clone(), on)
            }),
            iced::widget::container(name).width(Length::FillPortion(3)).clip(true),
            iced::widget::container(text(crate::ui::ellipsize(&versions, ((self.list_width() * 0.4) / 7.3) as usize).to_string()).size(12).font(iced::Font::MONOSPACE).color(sub_c).wrapping(iced::widget::text::Wrapping::None)).width(Length::FillPortion(4)).clip(true),
            text(repo).size(11).color(muted).width(Length::FillPortion(2)),
            text(if i.size > 0 { human(i.size) } else { String::new() }).size(11).color(muted).width(72).align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        self.tip(self.card(line), &i.summary)
    }
}

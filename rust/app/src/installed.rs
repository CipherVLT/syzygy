//! Installed tab: RPM + Flatpak inventory with filter, user-installed toggle and safe removal.

use std::collections::HashSet;

use iced::widget::{checkbox, column, row, scrollable, text};
use iced::{Element, Length, Task};
use syzygy_core::installed as core;
use syzygy_core::models::{Package, Source};

use crate::{Msg, SourceFilter, State};

const PAGE: usize = 200;

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub packages: Vec<Package>,
    pub user_installed: HashSet<String>,
    pub protected: Vec<String>,
    pub running_kernel: String,
    /// `core::haystack` of every package, same order (built once per load).
    pub hay: Vec<String>,
}

impl Inventory {
    pub fn index(&mut self) { self.hay = self.packages.iter().map(core::haystack).collect(); }
}

pub struct InstalledState {
    pub loaded: bool,
    loading: bool,
    inv: Inventory,
    filter: String,
    source: SourceFilter,
    user_only: bool,
    shown: usize,
}

impl Default for InstalledState {
    fn default() -> Self {
        Self { loaded: false, loading: false, inv: Inventory::default(), filter: String::new(), source: SourceFilter::All, user_only: false, shown: PAGE }
    }
}

impl InstalledState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    fn visible(&self) -> Vec<&Package> {
        let terms = core::filter_terms(&self.filter);
        self.inv.packages.iter().zip(&self.inv.hay)
            .filter(|(p, _)| self.source.allows(p))
            .filter(|(p, _)| !self.user_only || p.source == Source::Flatpak || self.inv.user_installed.contains(&p.name))
            .filter(|(_, h)| terms.iter().all(|t| h.contains(t.as_str())))
            .map(|(p, _)| p)
            .collect()
    }
}

fn load_inventory() -> Inventory {
    let user_handle = std::thread::spawn(core::user_installed_names);
    let mut packages = core::list_rpms();
    packages.extend(core::list_flatpak_apps());
    packages.sort_by_key(|p| p.name.to_lowercase());
    let mut inv = Inventory {
        packages,
        user_installed: user_handle.join().unwrap_or_default(),
        protected: core::protected_patterns(),
        running_kernel: core::running_kernel(),
        hay: vec![],
    };
    inv.index();
    inv
}

impl InstalledState {
    pub fn demo_seed(&mut self) {
        let rows = [("abattis-cantarell-vf-fonts", "0.301-18.fc45", Source::Dnf, "192.7 KiB"), ("accountsservice", "26.27.3-2.fc45", Source::Dnf, "418.6 KiB"),
            ("adwaita-icon-theme", "51.0-1.fc45", Source::Dnf, "888.7 KiB"), ("kernel-core", "6.20.1-1.fc45", Source::Dnf, "74.1 MiB"),
            ("mangowm", "0.8-1.fc45", Source::Terra, "3.2 MiB"), ("ProtonPlus", "0.6.10", Source::Flatpak, "52.3 MB")];
        for (n, v, s, size) in rows {
            let mut p = Package::new(n, v, s);
            p.installed = true; p.arch = "x86_64".into(); p.size = Some(size.into());
            if s == Source::Flatpak { p.app_id = Some("com.vysp3r.ProtonPlus".into()); }
            self.inv.packages.push(p);
        }
        self.inv.index();
        self.inv.protected = vec!["systemd".into()];
        self.inv.running_kernel = "6.20.1-1.fc45.x86_64".into();
        self.loaded = true;
    }
}

impl State {
    pub fn load_installed(&mut self) -> Task<Msg> {
        self.installed.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(load_inventory).await.unwrap_or_default() }, Msg::InstalledLoaded)
    }

    pub fn update_installed(&mut self, msg: Msg) -> Task<Msg> {
        let s = &mut self.installed;
        match msg {
            Msg::InstalledLoaded(inv) => {
                s.inv = inv;
                s.loaded = true;
                s.loading = false;
            }
            Msg::InstalledFilter(f) => { s.filter = f; s.shown = PAGE; }
            Msg::InstalledSource(v) => { s.source = v; s.shown = PAGE; }
            Msg::InstalledUserOnly(v) => { s.user_only = v; s.shown = PAGE; }
            Msg::InstalledMore => s.shown += PAGE,
            Msg::InstalledReload => return self.load_installed(),
            _ => {}
        }
        Task::none()
    }

    pub fn installed_page(&self) -> Element<'_, Msg> {
        let s = &self.installed;
        let visible = s.visible();
        let controls = row![
            self.input("Filter installed software…", &s.filter, Msg::InstalledFilter).width(Length::Fill),
            self.segmented(&[(SourceFilter::All, "All"), (SourceFilter::Rpm, "RPM"), (SourceFilter::Terra, "Terra"), (SourceFilter::Flatpak, "Flatpak")], s.source, Msg::InstalledSource),
            checkbox(s.user_only).label("User-installed only").size(15).text_size(12).on_toggle(Msg::InstalledUserOnly),
            self.chip(crate::icons::Icon::Refresh, "Reload", Msg::InstalledReload),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);

        let status = if s.loading && !s.loaded {
            "Reading the RPM database…".to_string()
        } else {
            let rpm = visible.iter().filter(|p| p.source != Source::Flatpak).count();
            format!("{} shown  ·  {rpm} RPM, {} Flatpak{}", visible.len(), visible.len() - rpm, if s.loading { "  ·  refreshing…" } else { "" })
        };

        let mut list = column![].spacing(4);
        for p in visible.iter().take(s.shown) {
            let lock = core::lock_reason(p, &s.inv.protected, &s.inv.running_kernel);
            list = list.push(self.package_row(p, lock, false));
        }
        if visible.len() > s.shown {
            let left = visible.len() - s.shown;
            list = list.push(self.chip(crate::icons::Icon::Refresh, &format!("Show {} more ({left} left)", PAGE.min(left)), Msg::InstalledMore));
        }
        column![controls, text(status).size(12).color(self.col("muted")), scrollable(list.padding([0, 8])).height(Length::Fill).width(Length::Fill)]
            .spacing(10)
            .height(Length::Fill)
            .into()
    }
}

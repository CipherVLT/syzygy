//! Flatpak tab: installed apps (runtimes stay out of sight – Flatpak installs and keeps the ones
//! apps need), per-app Remove, Update all, and Repair. Nothing here removes a runtime.

use iced::widget::{column, row, scrollable, text};
use iced::{Element, Length, Task};
use syzygy_core::installed::list_flatpak_apps;
use syzygy_core::models::Package;

use crate::icons::Icon;
use crate::{Msg, State};

#[derive(Default)]
pub struct FlatpakState {
    pub loaded: bool,
    loading: bool,
    apps: Vec<Package>,
    filter: String,
}

impl FlatpakState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    fn visible(&self) -> impl Iterator<Item = &Package> {
        let f = self.filter.to_lowercase();
        self.apps.iter().filter(move |p| {
            f.is_empty() || p.name.to_lowercase().contains(&f) || p.app_id.as_deref().unwrap_or("").to_lowercase().contains(&f)
        })
    }

    pub fn demo_seed(&mut self) {
        use syzygy_core::models::Source;
        for (n, id, v, size, inst) in [("2009scape", "org._2009scape.Launcher", "1.8.1", "182.4 MB", "system"), ("ProtonPlus", "com.vysp3r.ProtonPlus", "0.6.10", "52.3 MB", "system"),
            ("The Honkers Railway Launcher", "moe.launcher.the-honkers-railway-launcher", "1.15.3", "94.0 MB", "system"), ("The Honkers Railway Launcher Deluxe Edition", "moe.x.y", "1.15.3", "94.0 MB", "system"), ("Space Cadet Pinball", "io.github.k4zmu2a.spacecadetpinball", "2.1.0", "4.8 MB", "user")] {
            let mut p = Package::new(n, v, Source::Flatpak);
            p.installed = true; p.app_id = Some(id.into()); p.branch = Some("stable".into()); p.arch = "x86_64".into();
            p.size = Some(format!("{size} · flathub")); p.installation = inst.into();
            p.summary = "Removing keeps your app data in ~/.var/app".into();
            self.apps.push(p);
        }
        self.loaded = true;
    }
}

fn load() -> Vec<Package> {
    let mut apps = list_flatpak_apps();
    for p in &mut apps {
        let size = p.size.take().unwrap_or_default();
        let origin = if p.repo.is_empty() { p.installation.clone() } else { p.repo.clone() };
        p.size = Some(if size.is_empty() { origin } else { format!("{size} · {origin}") });
        p.summary = "Removing keeps your app data in ~/.var/app".into();
    }
    apps.sort_by_key(|p| p.name.to_lowercase());
    apps
}

impl State {
    pub fn load_flatpak(&mut self) -> Task<Msg> {
        self.flatpak.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(load).await.unwrap_or_default() }, Msg::FlatpakLoaded)
    }

    pub fn update_flatpak(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::FlatpakLoaded(apps) => {
                self.flatpak.apps = apps;
                self.flatpak.loaded = true;
                self.flatpak.loading = false;
            }
            Msg::FlatpakFilter(f) => self.flatpak.filter = f,
            Msg::FlatpakReload => return self.load_flatpak(),
            Msg::FlatpakUpdateAll => return self.start_run("Updating Flatpaks".into(), vec![syzygy_core::flatpak::cmd_update_all()]),
            Msg::FlatpakRepair => {
                if self.confirm.as_deref() != Some("flatpak:repair") {
                    self.confirm = Some("flatpak:repair".into());
                    return Task::none();
                }
                return self.start_run("Repairing the Flatpak installation".into(), vec![syzygy_core::flatpak::cmd_repair_system()]);
            }
            _ => {}
        }
        Task::none()
    }

    pub fn flatpak_page(&self) -> Element<'_, Msg> {
        let s = &self.flatpak;
        let idle = !self.running();
        let repair: Element<'_, Msg> = if self.confirm.as_deref() == Some("flatpak:repair") {
            row![
                self.danger_button("Confirm repair", idle.then_some(Msg::FlatpakRepair)),
                self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext")),
            ].spacing(6).into()
        } else {
            self.ghost("Repair", idle.then_some(Msg::FlatpakRepair), self.col("subtext"))
        };
        let controls = row![
            self.input("Filter apps by name or ID…", &s.filter, Msg::FlatpakFilter).width(Length::Fill),
            self.chip(Icon::Refresh, "Reload", Msg::FlatpakReload),
            repair,
            self.primary("Update all", idle.then_some(Msg::FlatpakUpdateAll)),
        ].spacing(10).align_y(iced::Alignment::Center);

        let shown: Vec<&Package> = s.visible().collect();
        let status = if s.loading && !s.loaded {
            "Listing installed Flatpaks…".to_string()
        } else if self.confirm.as_deref() == Some("flatpak:repair") {
            "Repair verifies the system installation and re-downloads damaged files. It can take a while.".to_string()
        } else {
            format!("{} apps{}  ·  runtimes are managed by Flatpak and left alone", shown.len(), if s.loading { "  ·  refreshing…" } else { "" })
        };

        let mut list = column![].spacing(4);
        for p in shown {
            list = list.push(self.package_row(p, None, false));
        }
        if s.loaded && s.apps.is_empty() {
            list = list.push(text("No Flatpak apps installed.").size(13).color(self.col("subtext")));
        }
        column![controls, text(status).size(12).color(self.col("muted")), scrollable(list.padding([0, 8])).height(Length::Fill).width(Length::Fill)]
            .spacing(10).height(Length::Fill).into()
    }
}

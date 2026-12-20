//! Repos tab: every configured DNF repository with clear status and enable/disable, one-click
//! setups (Terra, RPM Fusion, Flathub) and COPR add/remove. Terra is a normal source here.
//! Terra's replacement sub-repos (mesa/nvidia/extras/multimedia) can be turned off, never on.

use iced::widget::{column, row, scrollable, text, Space};
use iced::{Element, Length, Task};
use syzygy_core::repos::{self, can_enable, is_valid_copr_slug, FlathubState, Kind, Repo, Setup};
use syzygy_core::terra::TerraStatus;

use crate::icons::Icon;
use crate::{Msg, State};

#[derive(Clone, Debug)]
pub enum ReposMsg {
    Loaded(Vec<Repo>, Setup),
    Reload,
    Filter(KindFilter),
    Toggle(String),
    CoprInput(String),
    CoprAdd,
    CoprRemove(String),
    RpmFusion,
    Flathub,
    InstallCoprPlugin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindFilter { All, Only(Kind) }

pub struct ReposState {
    pub loaded: bool,
    loading: bool,
    repos: Vec<Repo>,
    setup: Setup,
    filter: KindFilter,
    copr_input: String,
    copr_error: bool,
}

impl Default for ReposState {
    fn default() -> Self {
        Self { loaded: false, loading: false, repos: vec![], setup: Setup::default(), filter: KindFilter::All, copr_input: String::new(), copr_error: false }
    }
}

impl ReposState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    pub fn demo_seed(&mut self) {
        let r = |id: &str, name: &str, on: bool| Repo { id: id.into(), name: name.into(), enabled: on };
        self.repos = vec![
            r("fedora", "Fedora 45 - x86_64", true), r("updates", "Fedora 45 - x86_64 - Updates", true), r("terra", "Terra 45", true),
            r("copr:copr.fedorainfracloud.org:atim:heroic-games-launcher", "Copr repo for heroic-games-launcher owned by atim", true),
            r("rpmfusion-free", "RPM Fusion for Fedora 45 - Free", true), r("google-chrome", "google-chrome", true),
            r("terra-mesa", "Terra 45 Mesa", false), r("terra-nvidia", "Terra 45 NVIDIA", false), r("terra-source", "Terra 45 - Source", false), r("updates-testing", "Fedora 45 - Updates Testing", false),
        ];
        self.setup = Setup { rpmfusion_free: true, rpmfusion_nonfree: false, flathub: FlathubState::Filtered, has_flatpak: true, has_copr: true };
        self.loaded = true;
    }
}

fn load() -> (Vec<Repo>, Setup) { (repos::list_repositories(), repos::get_setup()) }

impl State {
    pub fn load_repos(&mut self) -> Task<Msg> {
        self.repos.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(load).await.unwrap_or_default() }, |(r, s)| Msg::Repos(ReposMsg::Loaded(r, s)))
    }

    /// First click arms the confirmation; the second runs. Returns true when it may proceed.
    fn armed(&mut self, key: &str) -> bool {
        if self.confirm.as_deref() == Some(key) { return true; }
        self.confirm = Some(key.to_string());
        false
    }

    pub fn update_repos(&mut self, msg: ReposMsg) -> Task<Msg> {
        match msg {
            ReposMsg::Loaded(r, s) => { self.repos.repos = r; self.repos.setup = s; self.repos.loaded = true; self.repos.loading = false; }
            ReposMsg::Reload => return self.load_repos(),
            ReposMsg::Filter(f) => self.repos.filter = f,
            ReposMsg::CoprInput(t) => { self.repos.copr_input = t; self.repos.copr_error = false; self.confirm = None; }
            _ if self.running() => {}
            ReposMsg::Toggle(id) => {
                let Some(repo) = self.repos.repos.iter().find(|r| r.id == id).cloned() else { return Task::none() };
                let on = !repo.enabled;
                if on && !can_enable(&id) { return Task::none(); }
                if repo.kind() == Kind::Fedora && !on && !self.armed(&format!("repo:{id}")) { return Task::none(); }
                let verb = if on { "Enabling" } else { "Disabling" };
                return self.start_run(format!("{verb} repository {id}"), vec![repos::cmd_set_enabled(&id, on)]);
            }
            ReposMsg::CoprAdd => {
                let slug = self.repos.copr_input.trim().to_string();
                if !is_valid_copr_slug(&slug) { self.repos.copr_error = true; return Task::none(); }
                if !self.armed("repo:copr:add") { return Task::none(); }
                self.repos.copr_input.clear();
                return self.start_run(format!("Enabling COPR {slug}"), vec![repos::cmd_copr_enable(&slug)]);
            }
            ReposMsg::CoprRemove(slug) => {
                if !self.armed(&format!("repo:copr:rm:{slug}")) { return Task::none(); }
                return self.start_run(format!("Removing COPR {slug}"), vec![repos::cmd_copr_remove(&slug)]);
            }
            ReposMsg::RpmFusion => {
                if !self.armed("repo:rpmfusion") { return Task::none(); }
                let s = &self.repos.setup;
                let cmd = repos::cmd_rpmfusion(!s.rpmfusion_free, !s.rpmfusion_nonfree, &repos::fedora_version());
                return self.start_run("Installing RPM Fusion".into(), vec![cmd, repos::cmd_rpmfusion_verify()]);
            }
            ReposMsg::InstallCoprPlugin => return self.start_run("Installing the COPR plugin".into(), vec![repos::cmd_install_copr_plugin()]),
            ReposMsg::Flathub => return self.start_run("Enabling full Flathub".into(), repos::cmds_flathub()),
        }
        Task::none()
    }

    fn setup_card(&self, title: &str, detail: &str, status: Element<'static, Msg>, action: Element<'static, Msg>) -> Element<'static, Msg> {
        let c = column![row![text(title.to_string()).size(14).color(self.col("text")), Space::new().width(Length::Fill), status].align_y(iced::Alignment::Center),
            text(detail.to_string()).size(11).color(self.col("muted")), action].spacing(6);
        self.card(c).width(Length::FillPortion(1)).into()
    }

    fn setups(&self) -> Element<'_, Msg> {
        let idle = !self.running();
        let (ok, warn, muted) = (self.col("success"), self.col("warning"), self.col("muted"));
        let confirm = |this: &Self, key: &str, idle_label: &str, label: &str, msg: Msg, note: &str| -> Element<'static, Msg> {
            if this.confirm.as_deref() == Some(key) {
                column![text(note.to_string()).size(11).color(this.col("warning")),
                    row![this.primary(label, idle.then_some(msg)), this.ghost("Cancel", Some(Msg::CancelConfirm), this.col("subtext"))].spacing(6)].spacing(4).into()
            } else { this.primary(idle_label, idle.then_some(msg)) }
        };

        // Terra: a regular source, shown with plain status.
        let (t_badge, t_action): (Element<'static, Msg>, Element<'static, Msg>) = match self.terra {
            Some(TerraStatus::Enabled) => (self.badge("enabled", ok), self.ghost("Enabled", None, muted)),
            Some(TerraStatus::Disabled) => (self.badge("disabled", warn), self.primary("Enable Terra", idle.then_some(Msg::TerraEnable))),
            Some(TerraStatus::Missing) => (self.badge("not installed", muted), self.primary("Install terra-release", idle.then_some(Msg::TerraEnable))),
            None => (self.badge("checking…", muted), self.ghost("…", None, muted)),
        };
        let s = &self.repos.setup;
        let rf_done = s.rpmfusion_free && s.rpmfusion_nonfree;
        let rf_badge = self.badge(match (s.rpmfusion_free, s.rpmfusion_nonfree) { (true, true) => "free + nonfree", (true, false) => "free only", (false, true) => "nonfree only", _ => "not installed" }, if rf_done { ok } else { muted });
        let rf_action = if rf_done { self.ghost("Installed", None, muted) } else {
            confirm(self, "repo:rpmfusion", "Install RPM Fusion", "Confirm install", Msg::Repos(ReposMsg::RpmFusion), "Installs the missing RPM Fusion release package(s) for your Fedora version.") };
        let (fh_badge, fh_action): (Element<'static, Msg>, Element<'static, Msg>) = if !s.has_flatpak {
            (self.badge("no flatpak", muted), self.ghost("Flatpak not installed", None, muted))
        } else { match s.flathub {
            FlathubState::Enabled => (self.badge("full", ok), self.ghost("Enabled", None, muted)),
            FlathubState::Filtered => (self.badge("filtered", warn), self.primary("Enable full Flathub", idle.then_some(Msg::Repos(ReposMsg::Flathub)))),
            FlathubState::Disabled => (self.badge("disabled", warn), self.primary("Enable full Flathub", idle.then_some(Msg::Repos(ReposMsg::Flathub)))),
            FlathubState::Missing => (self.badge("not added", muted), self.primary("Add Flathub", idle.then_some(Msg::Repos(ReposMsg::Flathub)))),
        } };
        row![
            self.setup_card("Terra", "Fyra Labs community packages (base repo only)", t_badge, t_action),
            self.setup_card("RPM Fusion", "Extra codecs and drivers", rf_badge, rf_action),
            self.setup_card("Flathub", "Flatpak app store", fh_badge, fh_action),
        ].spacing(10).into()
    }

    fn repo_row<'a>(&'a self, r: &'a Repo) -> Element<'a, Msg> {
        let idle = !self.running();
        let kind = r.kind();
        let tint = match kind { Kind::Terra => self.col("success"), Kind::Copr => self.col("warning"), Kind::Fedora => self.col("muted"), _ => self.col("accent") };
        let id_text = self.name_text(&r.id, 44);
        let name = if self.show_extra_col() { crate::ui::ellipsize(&r.name, 46) } else { String::new() };
        let status = if r.enabled { self.badge("enabled", self.col("success")) } else { self.badge("disabled", self.col("muted")) };
        let ckey = format!("repo:{}", r.id);
        let toggle: Element<'_, Msg> = if self.confirm.as_deref() == Some(ckey.as_str()) {
            row![self.danger_button("Confirm", idle.then_some(Msg::Repos(ReposMsg::Toggle(r.id.clone())))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
        } else if r.enabled {
            self.ghost("Disable", idle.then_some(Msg::Repos(ReposMsg::Toggle(r.id.clone()))), self.col("subtext"))
        } else if can_enable(&r.id) {
            self.primary("Enable", idle.then_some(Msg::Repos(ReposMsg::Toggle(r.id.clone()))))
        } else {
            self.tip(self.ghost("Kept off", None, self.col("muted")), "Replaces core system packages (Mesa/NVIDIA/…). Syzygy never enables this Terra repo.")
        };
        let mut line = row![
            container_w(self.badge(kind.label(), tint), 96.0),
            container_w(text(id_text).size(13).color(self.col("text")).into(), if self.compact() { 170.0 } else { 330.0 }),
            text(name).size(12).color(self.col("muted")).width(Length::Fill),
            status, toggle,
        ].spacing(12).align_y(iced::Alignment::Center);
        if let Some(slug) = r.copr_slug() {
            let key = format!("repo:copr:rm:{slug}");
            let rm: Element<'_, Msg> = if self.confirm.as_deref() == Some(key.as_str()) {
                row![self.danger_button("Remove COPR", idle.then_some(Msg::Repos(ReposMsg::CoprRemove(slug.clone())))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
            } else if !self.repos.setup.has_copr { self.tip(self.ghost("Remove", None, self.col("muted")), "Needs the dnf copr plugin – install it from the box above.") } else { self.ghost("Remove", idle.then_some(Msg::Repos(ReposMsg::CoprRemove(slug.clone()))), self.col("danger")) };
            line = line.push(rm);
        }
        let tipbody = format!("{}\n{}", r.id, r.name);
        self.tip(self.card(line), &tipbody)
    }

    pub fn repos_page(&self) -> Element<'_, Msg> {
        let s = &self.repos;
        let idle = !self.running();
        let mut opts: Vec<(KindFilter, &str)> = vec![(KindFilter::All, "All")];
        // Only offer kinds that actually exist on this system (e.g. no empty "Third-party" bucket).
        for k in [Kind::Fedora, Kind::Terra, Kind::RpmFusion, Kind::Copr, Kind::ThirdParty] {
            if s.repos.iter().any(|r| r.kind() == k) { opts.push((KindFilter::Only(k), k.label())); }
        }

        let copr_msg = if !s.setup.has_copr && s.loaded { "The dnf copr plugin isn't installed – install it to add or remove COPR repos." } else if self.confirm.as_deref() == Some("repo:copr:add") { "Confirm: COPR repos are built by community members, not Fedora." } else if s.copr_error { "Use owner/project or @group/project." } else { "" };
        let add_label = if self.confirm.as_deref() == Some("repo:copr:add") { "Confirm enable" } else { "Enable COPR" };
        let copr = row![
            self.input("Add COPR: owner/project or @group/project", &s.copr_input, |t| Msg::Repos(ReposMsg::CoprInput(t))).width(Length::Fill)
                .on_submit(Msg::Repos(ReposMsg::CoprAdd)),
            if s.setup.has_copr || !s.loaded { self.primary(add_label, (idle && !s.copr_input.trim().is_empty()).then_some(Msg::Repos(ReposMsg::CoprAdd))) }
            else { self.tip(self.primary("Install COPR plugin", idle.then_some(Msg::Repos(ReposMsg::InstallCoprPlugin))), "COPR needs the dnf copr plugin, which isn't installed.") },
        ].spacing(10).align_y(iced::Alignment::Center);

        let shown: Vec<&Repo> = s.repos.iter().filter(|r| match s.filter { KindFilter::All => true, KindFilter::Only(k) => r.kind() == k }).collect();
        let enabled = s.repos.iter().filter(|r| r.enabled).count();
        let status = if s.loading && !s.loaded { "Reading repositories…".to_string() } else {
            format!("{} repositories  ·  {} enabled  ·  {} COPR", s.repos.len(), enabled, s.repos.iter().filter(|r| r.kind() == Kind::Copr).count()) };

        let mut list = column![].spacing(4);
        for r in shown { list = list.push(self.repo_row(r)); }
        let controls = row![self.segmented(&opts, s.filter, |f| Msg::Repos(ReposMsg::Filter(f))), Space::new().width(Length::Fill), self.chip(Icon::Refresh, "Reload", Msg::Repos(ReposMsg::Reload))].align_y(iced::Alignment::Center);
        column![
            self.setups(), copr,
            text(copr_msg).size(11).color(self.col("warning")),
            controls,
            text(status).size(12).color(self.col("muted")),
            scrollable(list.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 8.0, left: 0.0 })).height(Length::Fill).width(Length::Fill),
        ].spacing(8).height(Length::Fill).into()
    }
}

fn container_w(e: Element<'_, Msg>, w: f32) -> Element<'_, Msg> {
    iced::widget::container(e).width(w).clip(true).into()
}

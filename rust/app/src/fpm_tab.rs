//! FPM tab (Flatpak Manager): remotes, install from a local .flatpakref/.flatpak/.flatpakrepo
//! file, and per-app filesystem permission overrides. System-scope changes use pkexec; per-user scope and overrides run as you.

use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{border, Background, Border, Element, Length, Task};
use syzygy_core::fpm::{self, file_kind, Remote};
use syzygy_core::installed::list_flatpak_apps;
use syzygy_core::models::Package;

use crate::{Msg, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sub { Remotes, Install, Permissions }

#[derive(Clone, Debug)]
pub enum FpmMsg {
    Loaded(Vec<Remote>, Vec<Package>),
    Reload,
    Sub(Sub),
    NameInput(String),
    UrlInput(String),
    ToggleUser,
    AddRemote,
    ToggleRemote(String),
    RemoveRemote(String),
    FileInput(String),
    Browse,
    Picked(Option<String>),
    InstallFile,
    PickApp(String),
    Overrides(String, String),
    FsInput(String),
    Grant,
    Revoke,
    Reset,
}

pub struct FpmState {
    pub loaded: bool,
    loading: bool,
    sub: Sub,
    remotes: Vec<Remote>,
    apps: Vec<Package>,
    name: String,
    url: String,
    user: bool,
    file: String,
    app: Option<String>,
    overrides: String,
    fs: String,
    warn: String,
}

impl Default for FpmState {
    fn default() -> Self {
        Self { loaded: false, loading: false, sub: Sub::Remotes, remotes: vec![], apps: vec![], name: String::new(), url: String::new(), user: false, file: String::new(), app: None, overrides: String::new(), fs: "xdg-download".into(), warn: String::new() }
    }
}

impl FpmState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }
    pub fn on_permissions(&self) -> bool { self.loaded && self.sub == Sub::Permissions }

    pub fn demo_seed(&mut self, sub: &str) {
        use syzygy_core::models::Source;
        let r = |n: &str, t: &str, u: &str, o: &str| Remote { name: n.into(), title: t.into(), url: u.into(), options: o.into(), enabled: !o.contains("disabled") };
        self.remotes = vec![r("flathub", "Flathub", "https://dl.flathub.org/repo/", "system,filtered"), r("fedora", "Fedora Flatpaks", "oci+https://registry.fedoraproject.org", "system,disabled"), r("flathub-beta", "Flathub beta", "https://dl.flathub.org/beta-repo/", "user")];
        for (n, id) in [("ProtonPlus", "com.vysp3r.ProtonPlus"), ("2009scape", "org._2009scape.Launcher"), ("Space Cadet Pinball", "io.github.k4zmu2a.spacecadetpinball")] {
            let mut p = Package::new(n, "1.0", Source::Flatpak); p.app_id = Some(id.into()); self.apps.push(p);
        }
        self.sub = if sub.contains("install") { Sub::Install } else if sub.contains("perms") { Sub::Permissions } else { Sub::Remotes };
        self.app = Some("com.vysp3r.ProtonPlus".into());
        self.overrides = "[Context]\nfilesystems=xdg-download;/mnt/games;".into();
        self.file = "~/Downloads/org.example.App.flatpakref".into();
        self.loaded = true;
    }
}

fn load() -> (Vec<Remote>, Vec<Package>) {
    let mut apps = list_flatpak_apps();
    apps.sort_by_key(|p| p.name.to_lowercase());
    (fpm::list_remotes(), apps)
}

impl State {
    pub fn load_fpm(&mut self) -> Task<Msg> {
        self.fpm.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(load).await.unwrap_or_default() }, |(r, a)| Msg::Fpm(FpmMsg::Loaded(r, a)))
    }

    pub fn load_overrides(&self) -> Task<Msg> {
        let Some(app) = self.fpm.app.clone() else { return Task::none() };
        let id = app.clone();
        Task::perform(async move { tokio::task::spawn_blocking(move || fpm::get_overrides(&id)).await.unwrap_or_default() }, move |o| Msg::Fpm(FpmMsg::Overrides(app.clone(), o)))
    }

    /// Two-click guard. First call arms `key` and returns false.
    fn arm(&mut self, key: &str) -> bool {
        if self.confirm.as_deref() == Some(key) { return true; }
        self.confirm = Some(key.to_string());
        false
    }

    pub fn update_fpm(&mut self, msg: FpmMsg) -> Task<Msg> {
        self.fpm.warn.clear();
        match msg {
            FpmMsg::Loaded(r, a) => {
                self.fpm.remotes = r;
                self.fpm.apps = a;
                self.fpm.loaded = true;
                self.fpm.loading = false;
                let valid = self.fpm.app.as_ref().is_some_and(|id| self.fpm.apps.iter().any(|p| p.app_id.as_deref() == Some(id)));
                if !valid { self.fpm.app = self.fpm.apps.first().and_then(|p| p.app_id.clone()); }
                return self.load_overrides();
            }
            FpmMsg::Reload => return self.load_fpm(),
            FpmMsg::Sub(s) => { self.fpm.sub = s; self.confirm = None; }
            FpmMsg::NameInput(t) => { self.fpm.name = t; self.confirm = None; }
            FpmMsg::UrlInput(t) => { self.fpm.url = t; self.confirm = None; }
            FpmMsg::ToggleUser => self.fpm.user = !self.fpm.user,
            FpmMsg::FileInput(t) => { self.fpm.file = t; self.confirm = None; }
            FpmMsg::Browse => {
                if self.running() { return Task::none(); }
                let start = std::env::var("HOME").map(|h| format!("{h}/Downloads")).unwrap_or_default();
                return Task::perform(async move {
                    let mut d = rfd::AsyncFileDialog::new().set_title("Choose Flatpak file").add_filter("Flatpak files", &["flatpakref", "flatpak", "flatpakrepo"]);
                    if std::path::Path::new(&start).is_dir() { d = d.set_directory(&start); }
                    d.pick_file().await.map(|f| f.path().display().to_string())
                }, |p| Msg::Fpm(FpmMsg::Picked(p)));
            }
            FpmMsg::Picked(p) => {
                if let Some(p) = p {
                    if file_kind(&p).is_none() { self.fpm.warn = "Unsupported file type – pick a .flatpakref, .flatpak or .flatpakrepo file.".into(); }
                    self.fpm.file = p;
                    self.confirm = None;
                }
            }
            FpmMsg::FsInput(t) => { self.fpm.fs = t; self.confirm = None; }
            FpmMsg::Overrides(app, text) => { if self.fpm.app.as_deref() == Some(app.as_str()) { self.fpm.overrides = text; } }
            FpmMsg::PickApp(id) => {
                self.fpm.app = Some(id);
                self.fpm.overrides = "Loading…".into();
                self.confirm = None;
                return self.load_overrides();
            }
            _ if self.running() => {}
            FpmMsg::AddRemote => {
                let (name, url) = (self.fpm.name.trim().to_string(), self.fpm.url.trim().to_string());
                if !fpm::is_valid_remote_name(&name) { self.fpm.warn = "Remote name may only contain letters, digits, '.', '_' and '-'.".into(); return Task::none(); }
                if !fpm::is_valid_remote_url(&url) { self.fpm.warn = "Enter an https:// URL or a .flatpakrepo URL.".into(); return Task::none(); }
                let cmd = fpm::cmd_add_remote(&name, &url, self.fpm.user);
                self.fpm.name.clear();
                self.fpm.url.clear();
                return self.start_run(format!("Adding remote {name}"), vec![cmd]);
            }
            FpmMsg::ToggleRemote(name) => {
                let Some(r) = self.fpm.remotes.iter().find(|r| r.name == name).cloned() else { return Task::none() };
                let enable = !r.enabled;
                if !enable && name == "flathub" && !self.arm("fpm:toggle:flathub") { return Task::none(); }
                let cmd = fpm::cmd_toggle_remote(&name, enable, r.installation());
                return self.start_run(format!("{} remote {name}", if enable { "Enabling" } else { "Disabling" }), vec![cmd]);
            }
            FpmMsg::RemoveRemote(name) => {
                let Some(r) = self.fpm.remotes.iter().find(|r| r.name == name).cloned() else { return Task::none() };
                if !self.arm(&format!("fpm:rm:{name}")) { return Task::none(); }
                return self.start_run(format!("Removing remote {name}"), vec![fpm::cmd_remove_remote(&name, r.installation())]);
            }
            FpmMsg::InstallFile => {
                let path = fpm::expand_home(&self.fpm.file);
                let Some(kind) = file_kind(&path) else { self.fpm.warn = "Unsupported file type – use a .flatpakref, .flatpak or .flatpakrepo file.".into(); return Task::none() };
                if !std::path::Path::new(&path).is_file() { self.fpm.warn = format!("File not found: {path}"); return Task::none(); }
                if !self.arm("fpm:install") { return Task::none(); }
                let Some(cmd) = fpm::cmd_install_file(&path) else { return Task::none() };
                return self.start_run(kind.label().to_string(), vec![cmd]);
            }
            FpmMsg::Grant | FpmMsg::Revoke | FpmMsg::Reset => {
                let Some(app) = self.fpm.app.clone() else { return Task::none() };
                let fs = self.fpm.fs.trim().to_string();
                if msg_is_fs(&msg) && !fpm::is_valid_filesystem(&fs) { self.fpm.warn = "Use a preset (home, host, xdg-download…) or an absolute/~ path.".into(); return Task::none(); }
                let (title, cmd, key) = match msg {
                    FpmMsg::Grant => (format!("Granting {fs} for {app}"), fpm::cmd_grant(&app, &fs), fpm::is_broad_filesystem(&fs).then(|| "fpm:grant".to_string())),
                    FpmMsg::Revoke => (format!("Revoking {fs} for {app}"), fpm::cmd_revoke(&app, &fs), None),
                    _ => (format!("Resetting overrides for {app}"), fpm::cmd_reset(&app), Some("fpm:reset".to_string())),
                };
                if let Some(k) = key { if !self.arm(&k) { return Task::none(); } }
                return self.start_run(title, vec![cmd]);
            }
        }
        Task::none()
    }

    fn remote_row<'a>(&'a self, r: &'a Remote) -> Element<'a, Msg> {
        let idle = !self.running();
        let mut line = row![
            column![text(self.name_text(&r.title, 40)).size(13).color(self.col("text")), text(crate::ui::ellipsize(&r.url, if self.compact() { 40 } else { 80 })).size(11).color(self.col("muted"))].spacing(2).width(Length::Fill),
            self.badge(&r.name, self.col("muted")),
            self.badge(r.installation(), self.col("accent")),
            if r.enabled { self.badge("enabled", self.col("success")) } else { self.badge("disabled", self.col("muted")) },
        ].spacing(8).align_y(iced::Alignment::Center);
        if r.filtered() { line = line.push(self.badge("filtered", self.col("warning"))); }
        let (tk, rk) = (format!("fpm:toggle:{}", r.name), format!("fpm:rm:{}", r.name));
        if self.confirm.as_deref() == Some(tk.as_str()) {
            line = line.push(self.danger_button("Confirm disable", idle.then_some(Msg::Fpm(FpmMsg::ToggleRemote(r.name.clone())))));
            line = line.push(self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext")));
        } else if self.confirm.as_deref() == Some(rk.as_str()) {
            line = line.push(self.danger_button("Confirm remove", idle.then_some(Msg::Fpm(FpmMsg::RemoveRemote(r.name.clone())))));
            line = line.push(self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext")));
        } else {
            line = line.push(self.ghost(if r.enabled { "Disable" } else { "Enable" }, idle.then_some(Msg::Fpm(FpmMsg::ToggleRemote(r.name.clone()))), self.col("subtext")));
            line = line.push(self.ghost("Remove", idle.then_some(Msg::Fpm(FpmMsg::RemoveRemote(r.name.clone()))), self.col("danger")));
        }
        let mut c = column![line].spacing(4);
        if self.confirm.as_deref() == Some(tk.as_str()) { c = c.push(text("Apps installed from flathub stop receiving updates until it is enabled again.").size(11).color(self.col("warning"))); }
        if self.confirm.as_deref() == Some(rk.as_str()) { c = c.push(text("Uses --force: apps installed from it stay installed but can no longer be updated.").size(11).color(self.col("warning"))); }
        self.tip(self.card(c), &format!("{}\n{}\n{}", r.title, r.url, r.options))
    }

    fn remotes_page(&self) -> Element<'_, Msg> {
        let s = &self.fpm;
        let idle = !self.running();
        let add = self.card(column![
            text("Add remote").size(13).color(self.col("text")),
            row![
                self.input("name (e.g. flathub-beta)", &s.name, |t| Msg::Fpm(FpmMsg::NameInput(t))).width(Length::FillPortion(1)),
                self.input("https://flathub.org/beta-repo/flathub-beta.flatpakrepo", &s.url, |t| Msg::Fpm(FpmMsg::UrlInput(t))).width(Length::FillPortion(2)).on_submit(Msg::Fpm(FpmMsg::AddRemote)),
                self.ghost(if s.user { "Per-user ✓" } else { "Per-user" }, Some(Msg::Fpm(FpmMsg::ToggleUser)), if s.user { self.col("accent") } else { self.col("subtext") }),
                self.primary("Add", idle.then_some(Msg::Fpm(FpmMsg::AddRemote))),
            ].spacing(8).align_y(iced::Alignment::Center),
            text(if s.user { "Per-user remote: no password needed." } else { "System remote: asks for your password (pkexec). Tick Per-user to add it for your account only." }).size(11).color(self.col("muted")),
        ].spacing(8));
        let mut list = column![].spacing(4);
        for r in &s.remotes { list = list.push(self.remote_row(r)); }
        if s.loaded && s.remotes.is_empty() { list = list.push(text("No Flatpak remotes. Add Flathub from the Repos tab or with the form above.").size(13).color(self.col("subtext"))); }
        column![add, scrollable(list.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 8.0, left: 0.0 })).height(Length::Fill)].spacing(10).height(Length::Fill).into()
    }

    fn install_page(&self) -> Element<'_, Msg> {
        let s = &self.fpm;
        let idle = !self.running();
        let path = fpm::expand_home(&s.file);
        let kind = file_kind(&path);
        let armed = self.confirm.as_deref() == Some("fpm:install");
        let action: Element<'_, Msg> = if armed {
            row![self.danger_button("Confirm install", idle.then_some(Msg::Fpm(FpmMsg::InstallFile))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(8).into()
        } else { self.primary("Install", (idle && kind.is_some()).then_some(Msg::Fpm(FpmMsg::InstallFile))) };
        let mut c = column![
            text("Install a local Flatpak file").size(14).color(self.col("text")),
            text("• .flatpakref – a reference to an app in a remote (installs from the network)\n• .flatpak – a self-contained single-file bundle\n• .flatpakrepo – adds the remote it describes").size(12).color(self.col("muted")),
            row![self.input("Choose a .flatpakref, .flatpak or .flatpakrepo file…", &s.file, |t| Msg::Fpm(FpmMsg::FileInput(t))).width(Length::Fill).on_submit(Msg::Fpm(FpmMsg::InstallFile)), self.ghost("Browse…", idle.then_some(Msg::Fpm(FpmMsg::Browse)), self.col("subtext")), action].spacing(8).align_y(iced::Alignment::Center),
        ].spacing(8);
        if let Some(k) = kind { c = c.push(text(k.label()).size(11).color(self.col("accent"))); }
        else if !s.file.trim().is_empty() { c = c.push(text("Unsupported file type – use a .flatpakref, .flatpak or .flatpakrepo file.").size(11).color(self.col("warning"))); }
        if armed { c = c.push(text(format!("{} (system-wide, asks for your password):\n{path}\nOnly install files from sources you trust.", kind.map(|k| k.label()).unwrap_or(""))).size(12).color(self.col("warning"))); }
        column![self.card(c)].spacing(10).into()
    }

    fn permissions_page(&self) -> Element<'_, Msg> {
        let s = &self.fpm;
        let idle = !self.running() && s.app.is_some();
        let (text_c, accent, bd, surf) = (self.col("text"), self.col("accent"), self.col("border"), self.col("surface"));
        let mut apps = column![].spacing(2);
        for p in &s.apps {
            let Some(id) = p.app_id.clone() else { continue };
            let on = s.app.as_deref() == Some(id.as_str());
            let (hover, fg, accent_text) = (self.col("pill_hover"), self.col("subtext"), self.col("accent_text"));
            apps = apps.push(self.tip(button(text(self.name_text(&p.name, 28)).size(12)).width(Length::Fill).padding([5, 10]).on_press(Msg::Fpm(FpmMsg::PickApp(id.clone()))).style(move |_, st| button::Style {
                background: if on { Some(Background::Color(accent)) } else if matches!(st, button::Status::Hovered) { Some(Background::Color(hover)) } else { None },
                text_color: if on { accent_text } else { fg },
                border: Border { radius: border::radius(8), ..Default::default() }, ..Default::default() }), &format!("{}\n{id}", p.name)));
        }
        let left = container(scrollable(apps.padding(iced::Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 0.0 }))).width(230).height(Length::Fill);

        let mut chips = row![].spacing(4);
        for p in ["home", "host", "xdg-download", "xdg-documents", "xdg-pictures", "xdg-music"] {
            chips = chips.push(self.ghost(p, Some(Msg::Fpm(FpmMsg::FsInput(p.into()))), self.col("subtext")));
        }
        let broad = fpm::is_broad_filesystem(&s.fs);
        let grant: Element<'_, Msg> = if self.confirm.as_deref() == Some("fpm:grant") {
            row![self.danger_button("Confirm grant", idle.then_some(Msg::Fpm(FpmMsg::Grant))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
        } else { self.primary("Grant", idle.then_some(Msg::Fpm(FpmMsg::Grant))) };
        let reset: Element<'_, Msg> = if self.confirm.as_deref() == Some("fpm:reset") {
            row![self.danger_button("Confirm reset", idle.then_some(Msg::Fpm(FpmMsg::Reset))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
        } else { self.ghost("Reset all overrides", idle.then_some(Msg::Fpm(FpmMsg::Reset)), self.col("danger")) };
        let mut access = column![
            text("Filesystem access").size(14).color(text_c),
            text("Grant or revoke access for the selected app. Use a preset or a path; append :ro for read-only. Overrides are per-user (no password needed), like Flatseal.").size(12).color(self.col("muted")),
            chips,
            row![self.input("preset or path, e.g. xdg-download or /mnt/games:ro", &s.fs, |t| Msg::Fpm(FpmMsg::FsInput(t))).width(Length::Fill), grant, self.ghost("Revoke", idle.then_some(Msg::Fpm(FpmMsg::Revoke)), self.col("subtext")), reset].spacing(8).align_y(iced::Alignment::Center),
        ].spacing(8);
        if self.confirm.as_deref() == Some("fpm:grant") && broad {
            access = access.push(text(format!("Give {} access to {}? This weakens the sandbox considerably.", s.app.as_deref().unwrap_or(""), s.fs.trim())).size(12).color(self.col("warning")));
        }
        if self.confirm.as_deref() == Some("fpm:reset") {
            access = access.push(text(format!("Remove all per-user overrides for {}?", s.app.as_deref().unwrap_or(""))).size(12).color(self.col("warning")));
        }
        let overrides = container(scrollable(text(s.overrides.clone()).size(12).color(text_c).font(iced::Font::MONOSPACE)).width(Length::Fill)).padding(10).width(Length::Fill).height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(surf)), border: Border { color: bd, width: 1.0, radius: 10.0.into() }, ..Default::default() });
        let title = s.app.as_deref().unwrap_or("No app selected");
        let right = column![text(format!("Per-user overrides · {title}")).size(12).color(self.col("muted")), overrides, self.card(access)].spacing(8).width(Length::Fill).height(Length::Fill);
        if s.apps.is_empty() { return text("No Flatpak apps installed.").size(13).color(self.col("subtext")).into(); }
        row![left, right].spacing(10).height(Length::Fill).into()
    }

    pub fn fpm_page(&self) -> Element<'_, Msg> {
        let s = &self.fpm;
        let opts = [(Sub::Remotes, "Remotes"), (Sub::Install, "Install from file"), (Sub::Permissions, "Permissions")];
        let enabled = s.remotes.iter().filter(|r| r.enabled).count();
        let status = if s.loading && !s.loaded { "Reading Flatpak remotes and apps…".to_string() } else { format!("{} remotes ({} enabled)  ·  {} apps installed", s.remotes.len(), enabled, s.apps.len()) };
        let body = match s.sub { Sub::Remotes => self.remotes_page(), Sub::Install => self.install_page(), Sub::Permissions => self.permissions_page() };
        let warn = text(s.warn.clone()).size(12).color(self.col("warning"));
        column![
            row![self.segmented(&opts, s.sub, |x| Msg::Fpm(FpmMsg::Sub(x))), Space::new().width(Length::Fill), self.chip(crate::icons::Icon::Refresh, "Reload", Msg::Fpm(FpmMsg::Reload))].align_y(iced::Alignment::Center),
            text(status).size(12).color(self.col("muted")),
            warn,
            body,
        ].spacing(8).height(Length::Fill).into()
    }
}

fn msg_is_fs(m: &FpmMsg) -> bool { matches!(m, FpmMsg::Grant | FpmMsg::Revoke) }

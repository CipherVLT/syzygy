//! Kernels tab: installed kernels with Running / Default / flavor badges, set boot default,
//! exact-package removal (never the running kernel), install latest, (the initramfs rebuild lives in Updates and Maintenance).

use iced::widget::{column, row, scrollable, text, Space};
use iced::{Element, Length, Task};
use syzygy_core::kernels::{self, get_report, removal_block_reason, KernelEntry, Report};

use crate::icons::Icon;
use crate::{Msg, State};

#[derive(Clone, Debug)]
pub enum KernelsMsg {
    Loaded(Report),
    Reload,
    SetDefault(String),
    Remove(String),
    InstallLatest,
    CheckDefault,
    DefaultRead(Option<String>),
}

#[derive(Default)]
pub struct KernelsState {
    pub loaded: bool,
    loading: bool,
    checking: bool,
    report: Report,
    default_failed: bool,
}

impl KernelsState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    pub fn demo_seed(&mut self) {
        let k = |v: &str, f: &str, run: bool, def: bool, d: &str, pk: &[&str]| KernelEntry { version: v.into(), package_name: format!("{f}-core-{v}"), is_running: run, is_default: def, install_date: d.into(), flavor: f.into(), packages: pk.iter().map(|s| format!("{s}-{v}")).collect() };
        self.report = Report {
            kernels: vec![
                k("7.3.10-1.cachyos1.fc45.x86_64", "kernel-cachyos", true, true, "Sun Dec 20 2026", &["kernel-cachyos-core", "kernel-cachyos-modules", "kernel-cachyos-devel-matched"]),
                k("6.17.4-300.fc45.x86_64", "kernel", false, false, "Mon Dec 1 2026", &["kernel-core", "kernel-modules", "kernel-modules-core"]),
                k("6.16.9-200.fc45.x86_64", "kernel", false, false, "Mon Oct 6 2026", &["kernel-core", "kernel-modules", "kernel-modules-core"]),
            ],
            running: "7.3.10-1.cachyos1.fc45.x86_64".into(), default: Some("/boot/vmlinuz-7.3.10-1.cachyos1.fc45.x86_64".into()),
            installonly_limit: 3, backend: Some(kernels::Backend::Grubby),
        };
        self.loaded = true;
    }
}

impl State {
    pub fn load_kernels(&mut self) -> Task<Msg> {
        self.kernels.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(get_report).await.unwrap_or_default() }, |r| Msg::Kernels(KernelsMsg::Loaded(r)))
    }

    pub fn update_kernels(&mut self, msg: KernelsMsg) -> Task<Msg> {
        match msg {
            KernelsMsg::Loaded(r) => { self.kernels.default_failed = false; self.kernels.report = r; self.kernels.loaded = true; self.kernels.loading = false; }
            KernelsMsg::Reload => return self.load_kernels(),
            KernelsMsg::DefaultRead(d) => {
                self.kernels.checking = false;
                match d { Some(d) => { self.kernels.report.apply_default(d); self.kernels.default_failed = false; } None => self.kernels.default_failed = true }
            }
            _ if self.running() => {}
            KernelsMsg::CheckDefault => {
                self.kernels.checking = true;
                return Task::perform(async { tokio::task::spawn_blocking(kernels::read_default_privileged).await.unwrap_or(None) }, |d| Msg::Kernels(KernelsMsg::DefaultRead(d)));
            }
            KernelsMsg::InstallLatest => return self.start_run("Installing the latest kernel".into(), vec![kernels::cmd_install_latest()]),
            KernelsMsg::SetDefault(v) => {
                let Some(e) = self.kernels.report.kernels.iter().find(|e| e.version == v) else { return Task::none() };
                if e.is_default || self.kernels.report.backend.is_none() { return Task::none(); }
                if self.confirm.as_deref() != Some(&format!("kernel:def:{v}")) { self.confirm = Some(format!("kernel:def:{v}")); return Task::none(); }
                return self.start_run(format!("Setting default kernel {v}"), vec![kernels::cmd_set_default(&v)]);
            }
            KernelsMsg::Remove(v) => {
                let r = &self.kernels.report;
                let Some(e) = r.kernels.iter().find(|e| e.version == v) else { return Task::none() };
                if removal_block_reason(e, r.kernels.len()).is_some() { return Task::none(); }
                if self.confirm.as_deref() != Some(&format!("kernel:rm:{v}")) { self.confirm = Some(format!("kernel:rm:{v}")); return Task::none(); }
                let cmd = kernels::cmd_remove(e);
                return self.start_run(format!("Removing kernel {v}"), vec![cmd]);
            }
        }
        Task::none()
    }

    fn kernel_card<'a>(&'a self, e: &'a KernelEntry, newest: bool) -> Element<'a, Msg> {
        let r = &self.kernels.report;
        let idle = !self.running();
        let mut head = row![text(self.name_text(&e.version, 60)).size(14).color(self.col("text"))].spacing(8).align_y(iced::Alignment::Center);
        if e.is_running { head = head.push(self.badge("Running", self.col("success"))); }
        if e.is_default { head = head.push(self.badge("Default", self.col("accent"))); }
        if e.flavor != "kernel" { head = head.push(self.badge(e.flavor.trim_start_matches("kernel-"), self.col("warning"))); }
        if newest { head = head.push(self.badge("Newest", self.col("muted"))); }

        let pkgs: Vec<String> = e.packages.iter().map(|p| p.rsplitn(3, '-').last().unwrap_or(p).to_string()).collect();
        let meta = format!("Installed {}  ·  {}", e.install_date, if pkgs.is_empty() { e.package_name.clone() } else { pkgs.join(", ") });
        let meta = if self.compact() { crate::ui::ellipsize(&meta, 70) } else { crate::ui::ellipsize(&meta, 150) };

        let def_key = format!("kernel:def:{}", e.version);
        let rm_key = format!("kernel:rm:{}", e.version);
        let block = removal_block_reason(e, r.kernels.len());

        let set_def: Element<'_, Msg> = if self.confirm.as_deref() == Some(def_key.as_str()) {
            row![self.primary("Confirm default", idle.then_some(Msg::Kernels(KernelsMsg::SetDefault(e.version.clone())))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
        } else if e.is_default {
            self.tip(self.ghost("Default", None, self.col("muted")), "Already the default boot entry")
        } else if r.backend.is_none() {
            self.tip(self.ghost("Set as default", None, self.col("muted")), "No grubby, bootctl or grub2-set-default found – install grubby")
        } else {
            self.ghost("Set as default", idle.then_some(Msg::Kernels(KernelsMsg::SetDefault(e.version.clone()))), self.col("subtext"))
        };
        let remove: Element<'_, Msg> = if let Some(why) = block {
            self.tip(self.ghost("Remove", None, self.col("muted")), why)
        } else if self.confirm.as_deref() == Some(rm_key.as_str()) {
            row![self.danger_button("Confirm remove", idle.then_some(Msg::Kernels(KernelsMsg::Remove(e.version.clone())))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
        } else {
            self.ghost("Remove", idle.then_some(Msg::Kernels(KernelsMsg::Remove(e.version.clone()))), self.col("danger"))
        };

        let mut body = column![
            row![head, Space::new().width(Length::Fill), set_def, remove].spacing(8).align_y(iced::Alignment::Center),
            text(meta).size(11).color(self.col("muted")),
        ].spacing(4);
        if self.confirm.as_deref() == Some(rm_key.as_str()) {
            let mut note = format!("Removes exactly: {}.", e.packages.join(", "));
            if e.is_default { note.push_str(" This is the default boot entry – set another kernel as default first, or the boot menu falls back to its first entry."); }
            body = body.push(text(note).size(11).color(self.col("warning")));
        }
        let tipbody = format!("{}\n{}\nInstalled {}", e.version, e.packages.join("\n"), e.install_date);
        self.tip(self.card(body), &tipbody)
    }

    pub fn kernels_page(&self) -> Element<'_, Msg> {
        let s = &self.kernels;
        let r = &s.report;
        let idle = !self.running();
        let mut controls = row![Space::new().width(Length::Fill), self.chip(Icon::Refresh, "Reload", Msg::Kernels(KernelsMsg::Reload))].spacing(10).align_y(iced::Alignment::Center);
        if r.backend.is_some() && r.default.is_none() {
            let label = if s.checking { "Checking…" } else { "Check default" };
            controls = controls.push(self.tip(self.ghost(label, (idle && !s.checking).then_some(Msg::Kernels(KernelsMsg::CheckDefault)), self.col("subtext")), "Asks for your password once to read which kernel boots by default"));
        }
        controls = controls.push(self.primary("Install latest kernel", idle.then_some(Msg::Kernels(KernelsMsg::InstallLatest))));

        let status = if s.loading && !s.loaded { "Reading installed kernels…".to_string() } else {
            let mut p = vec![format!("Running {}", r.running), format!("{} installed", r.kernels.len()), format!("DNF keeps the newest {}", r.installonly_limit)];
            p.push(match r.backend { Some(b) => format!("boot default via {}", b.label()), None => "install grubby to change the boot default".into() });
            if r.backend.is_some() && r.default.is_none() { p.push(if s.default_failed { "couldn't read the default (password dismissed or grubby failed)".into() } else { "default needs admin rights – use Check default".to_string() }); }
            p.join("  ·  ")
        };

        let mut list = column![].spacing(6);
        for (i, e) in r.kernels.iter().enumerate() { list = list.push(self.kernel_card(e, i == 0)); }
        if s.loaded && r.kernels.is_empty() {
            list = list.push(text("rpm reported no kernel-core packages – is this a container?").size(13).color(self.col("subtext")));
        }
        column![controls, text(status).size(12).color(self.col("muted")),
            scrollable(list.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 8.0, left: 0.0 })).height(Length::Fill).width(Length::Fill)]
            .spacing(10).height(Length::Fill).into()
    }
}

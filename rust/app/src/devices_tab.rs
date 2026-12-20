//! Devices tab: firmware (fwupd), graphics & driver profiles, PCI/USB inventory with details,
//! audio and network. fwupd actions run as you (the daemon asks polkit itself); driver installs
//! and removals go through pkexec. Everything that changes something asks first.

use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{border, Background, Border, Element, Length, Task};
use syzygy_core::devices::{self as dev, FirmwareReport, FwupdDevice, HardwareReport, PciDetails, PciDevice, ProfileId, ProfileState, UsbDevice};

use crate::{Msg, State};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key { Firmware, Gpu, Pci(String), Usb(String), Audio, Network, Raw }

#[derive(Clone, Debug)]
pub enum DevMsg {
    FwLoaded(FirmwareReport),
    /// Tab (re)opened or Reload pressed: scan firmware again.
    RescanFw,
    HwLoaded(HardwareReport),
    Reload,
    Select(Key),
    ShowPci(String),
    ShowUsb(String),
    Back,
    PciDetails(String, PciDetails),
    Profiles(String, Vec<ProfileState>),
    RefreshFw,
    UpdateAll,
    UpdateDevice(String),
    ProfInstall(ProfileId),
    ProfRemove(ProfileId),
}

#[derive(Clone, Debug, PartialEq)]
enum Detail { Pci(PciDevice), Usb(UsbDevice) }

pub struct DevState {
    pub loaded: bool,
    loading: bool,
    fw: Option<FirmwareReport>,
    hw: Option<HardwareReport>,
    key: Key,
    detail: Option<Detail>,
    details: Option<PciDetails>,
    profiles: Option<Vec<ProfileState>>,
    fw_refreshed: bool,
    fw_loading: bool,
}

impl Default for DevState {
    fn default() -> Self { Self { loaded: false, loading: false, fw: None, hw: None, key: Key::Firmware, detail: None, details: None, profiles: None, fw_refreshed: false, fw_loading: false } }
}

impl DevState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    pub fn demo_seed(&mut self, spec: &str) {
        let fwd = |n: &str, id: &str, cur: &str, av: &str, v: &str| FwupdDevice { name: n.into(), device_id: id.into(), current_version: cur.into(), available_version: av.into(), has_update: !av.is_empty(), summary: "Device firmware".into(), vendor: v.into(), updatable: true };
        self.fw = Some(FirmwareReport { available: true, devices: vec![fwd("UEFI dbx", "a1", "371", "417", "UEFI"), fwd("System Firmware", "a2", "F31", "", "Gigabyte"), fwd("Samsung SSD 980", "a3", "3B4QFXO7", "", "Samsung")] });
        let pci = dev::parse_pci_devices("0000:0a:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 21 [Radeon RX 6900 XT] [1002:73bf] (rev c0)\n\tSubsystem: Sapphire [1da2:e438]\n\tKernel driver in use: amdgpu\n\tKernel modules: amdgpu\n0000:00:14.0 USB controller [0c03]: AMD Starship USB 3.0 Host Controller [1022:149c]\n\tKernel driver in use: xhci_hcd\n0000:06:00.0 Ethernet controller [0200]: Realtek RTL8125 2.5GbE [10ec:8125] (rev 05)\n\tKernel driver in use: r8169\n");
        let usb = vec![UsbDevice { path: "1-4".into(), bus: "1".into(), devnum: "4".into(), vendor_id: "046d".into(), product_id: "c52b".into(), manufacturer: "Logitech".into(), product: "USB Receiver".into(), class_code: "03".into(), speed: "12 Mb/s".into(), usb_version: "2.00".into(), drivers: vec!["usbhid".into()] }];
        self.hw = Some(HardwareReport { pci, usb, audio_cards: vec![dev::AudioCard { index: "0".into(), card_id: "Generic".into(), driver: "HDA-Intel".into(), name: "HD-Audio Generic".into() }], audio_server: "PipeWire".into(),
            interfaces: vec![dev::NetInterface { name: "enp6s0".into(), mac: "aa:bb:cc:dd:ee:ff".into(), state: "up".into(), driver: "r8169".into(), wireless: false, speed: "2500 Mb/s".into() }], lspci_raw: String::new(), secure_boot: Some(false) });
        if spec.contains("gpu") { self.key = Key::Gpu; }
        if spec.contains("detail") {
            self.key = Key::Gpu;
            let d = self.hw.as_ref().unwrap().pci[0].clone();
            self.details = Some(PciDetails { enabled: Some(true), driver_version: "in-kernel (7.3.10)".into(), iommu_group: "15".into(), link: "16.0 GT/s PCIe x16".into(), numa_node: String::new() });
            self.profiles = Some(vec![ProfileState { id: ProfileId::MesaFreeworld, installed: false, installed_version: String::new(), available: true, reason: String::new() }]);
            self.detail = Some(Detail::Pci(d));
        }
        self.loaded = true;
    }
}

fn load_fw(refresh: bool) -> FirmwareReport { dev::get_firmware_report(refresh) }
fn load_hw() -> HardwareReport { dev::get_hardware_report() }

impl State {
    pub fn load_devices(&mut self) -> Task<Msg> {
        self.devices.loading = true;
        let mut tasks = vec![
            self.scan_firmware(),
            Task::perform(async { tokio::task::spawn_blocking(load_hw).await.unwrap_or_default() }, |r| Msg::Dev(DevMsg::HwLoaded(r))),
        ];
        if let Some(Detail::Pci(d)) = &self.devices.detail { if d.is_gpu() { tasks.push(self.load_profiles(d)); } }
        Task::batch(tasks)
    }

    /// Firmware status is never trusted from an old scan: every visit re-reads fwupd, and the
    /// metadata itself is refreshed once per session (and on Reload) so new LVFS releases show up.
    pub fn scan_firmware(&mut self) -> Task<Msg> {
        if self.devices.fw_loading { return Task::none(); }
        self.devices.fw_loading = true;
        let refresh = !self.devices.fw_refreshed;
        self.devices.fw_refreshed = true;
        Task::perform(async move { tokio::task::spawn_blocking(move || load_fw(refresh)).await.unwrap_or_default() }, |r| Msg::Dev(DevMsg::FwLoaded(r)))
    }

    fn load_profiles(&self, d: &PciDevice) -> Task<Msg> {
        let vendor = dev::gpu_vendor(&d.vendor_id, &d.description).to_string();
        let v2 = vendor.clone();
        Task::perform(async move { tokio::task::spawn_blocking(move || dev::profile_states(&v2)).await.unwrap_or_default() }, move |p| Msg::Dev(DevMsg::Profiles(vendor.clone(), p)))
    }

    fn arm_dev(&mut self, key: &str) -> bool {
        if self.confirm.as_deref() == Some(key) { return true; }
        self.confirm = Some(key.to_string());
        false
    }

    pub fn update_devices(&mut self, msg: DevMsg) -> Task<Msg> {
        match msg {
            DevMsg::FwLoaded(r) => { self.devices.fw = Some(r); self.devices.loaded = true; self.devices.loading = false; self.devices.fw_loading = false; }
            DevMsg::RescanFw => return self.scan_firmware(),
            DevMsg::HwLoaded(r) => { self.devices.hw = Some(r); self.devices.loaded = true; self.devices.loading = false; }
            DevMsg::Reload => { self.devices.fw = None; self.devices.hw = None; self.devices.fw_refreshed = false; self.devices.fw_loading = false; return self.load_devices(); }
            DevMsg::Select(k) => { self.devices.key = k; self.devices.detail = None; self.confirm = None; }
            DevMsg::Back => { self.devices.detail = None; self.confirm = None; }
            DevMsg::ShowPci(slot) => {
                let Some(d) = self.devices.hw.as_ref().and_then(|h| h.pci.iter().find(|d| d.slot == slot)).cloned() else { return Task::none() };
                self.devices.details = None;
                self.devices.profiles = None;
                self.confirm = None;
                let d2 = d.clone();
                let mut tasks = vec![Task::perform(async move { let s = d2.slot.clone(); (s, tokio::task::spawn_blocking(move || dev::get_pci_details(&d2)).await.unwrap_or_default()) }, |(s, x)| Msg::Dev(DevMsg::PciDetails(s, x)))];
                if d.is_gpu() { tasks.push(self.load_profiles(&d)); }
                self.devices.detail = Some(Detail::Pci(d));
                return Task::batch(tasks);
            }
            DevMsg::ShowUsb(path) => {
                if let Some(u) = self.devices.hw.as_ref().and_then(|h| h.usb.iter().find(|d| d.path == path)).cloned() { self.devices.detail = Some(Detail::Usb(u)); self.confirm = None; }
            }
            DevMsg::PciDetails(slot, d) => { if matches!(&self.devices.detail, Some(Detail::Pci(p)) if p.slot == slot) { self.devices.details = Some(d); } }
            DevMsg::Profiles(_, p) => { self.devices.profiles = Some(p); }
            _ if self.running() => {}
            DevMsg::RefreshFw => return self.start_run("Refreshing firmware metadata".into(), vec![dev::cmd_fwupd_refresh()]),
            DevMsg::UpdateAll => {
                if !self.arm_dev("dev:fwall") { return Task::none(); }
                return self.start_run("Updating firmware".into(), vec![dev::cmd_fwupd_update()]);
            }
            DevMsg::UpdateDevice(id) => {
                let Some(d) = self.devices.fw.as_ref().and_then(|f| f.devices.iter().find(|d| d.device_id == id)).cloned() else { return Task::none() };
                if !self.arm_dev(&format!("dev:fw:{id}")) { return Task::none(); }
                return self.start_run(format!("Updating {}", d.name), vec![dev::cmd_fwupd_update_device(&id)]);
            }
            DevMsg::ProfInstall(id) => {
                let Some(cmd) = dev::profile_install(id) else { return Task::none() };
                if !self.arm_dev(&format!("dev:pi:{id:?}")) { return Task::none(); }
                return self.start_run(format!("Installing {}", dev::profile(id).title), vec![cmd]);
            }
            DevMsg::ProfRemove(id) => {
                let Some(cmd) = dev::profile_remove(id) else { return Task::none() };
                if !self.arm_dev(&format!("dev:pr:{id:?}")) { return Task::none(); }
                return self.start_run(format!("Removing {}", dev::profile(id).title), vec![cmd]);
            }
        }
        Task::none()
    }

    // ------------------------------------------------------------------ nav
    fn nav_button<'a>(&self, label: String, count: Option<usize>, key: Key) -> Element<'a, Msg> {
        let on = self.devices.key == key;
        let (accent, accent_text, hover, fg) = (self.col("accent"), self.col("accent_text"), self.col("pill_hover"), self.col("subtext"));
        let shown = if self.compact() { crate::ui::truncate(&label, 17) } else { crate::ui::ellipsize(&label, 26) };
        let content = row![text(shown).size(12), Space::new().width(Length::Fill), text(count.map(|c| c.to_string()).unwrap_or_default()).size(11)].spacing(6);
        self.tip(button(content).width(Length::Fill).padding([5, 10]).on_press(Msg::Dev(DevMsg::Select(key))).style(move |_, st| button::Style {
            background: if on { Some(Background::Color(accent)) } else if matches!(st, button::Status::Hovered) { Some(Background::Color(hover)) } else { None },
            text_color: if on { accent_text } else { fg }, border: Border { radius: border::radius(8), ..Default::default() }, ..Default::default() }), &label)
    }

    fn nav(&self) -> Element<'_, Msg> {
        let mut c = column![].spacing(2);
        let head = |t: &str| text(t.to_string()).size(10).color(self.col("muted"));
        let updates = self.devices.fw.as_ref().map(|f| f.updates()).filter(|n| *n > 0);
        c = c.push(head("FIRMWARE")).push(self.nav_button("Firmware updates".into(), updates, Key::Firmware));
        c = c.push(head("HARDWARE")).push(self.nav_button("Graphics & drivers".into(), None, Key::Gpu));
        if let Some(hw) = &self.devices.hw {
            let mut cats: Vec<(String, usize)> = vec![];
            for d in hw.pci.iter().filter(|d| !d.is_gpu()) { let cat = d.category(); match cats.iter_mut().find(|(n, _)| *n == cat) { Some(e) => e.1 += 1, None => cats.push((cat, 1)) } }
            cats.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
            if !cats.is_empty() { c = c.push(head("PCI")); }
            for (n, k) in cats { c = c.push(self.nav_button(n.clone(), Some(k), Key::Pci(n))); }
            let mut ucats: Vec<(String, usize)> = vec![];
            for d in &hw.usb { let cat = d.class_name(); match ucats.iter_mut().find(|(n, _)| *n == cat) { Some(e) => e.1 += 1, None => ucats.push((cat, 1)) } }
            ucats.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
            if !ucats.is_empty() { c = c.push(head("USB")); }
            for (n, k) in ucats { c = c.push(self.nav_button(n.clone(), Some(k), Key::Usb(n))); }
        }
        c = c.push(head("SYSTEM")).push(self.nav_button("Audio".into(), None, Key::Audio)).push(self.nav_button("Network interfaces".into(), None, Key::Network)).push(self.nav_button("Raw lspci".into(), None, Key::Raw));
        container(scrollable(c.padding(iced::Padding { top: 0.0, right: 10.0, bottom: 8.0, left: 0.0 }))).width(if self.compact() { 170 } else { 230 }).height(Length::Fill).into()
    }

    // ------------------------------------------------------------------ pages
    fn info_card<'a>(&self, title: String, badges: Vec<(String, iced::Color)>, meta: String, desc: String) -> Element<'a, Msg> {
        let mut head = row![text(title).size(13).color(self.col("text")), Space::new().width(Length::Fill)].spacing(8).align_y(iced::Alignment::Center);
        for (b, c) in badges { head = head.push(self.badge(&b, c)); }
        let mut c = column![head].spacing(3);
        if !desc.is_empty() { c = c.push(text(desc).size(12).color(self.col("subtext"))); }
        if !meta.is_empty() { c = c.push(text(meta).size(11).color(self.col("muted"))); }
        self.card(c).into()
    }

    fn firmware_page(&self) -> Element<'_, Msg> {
        let idle = !self.running();
        let Some(fw) = &self.devices.fw else { return text("Refreshing firmware metadata and checking for updates…").size(13).color(self.col("subtext")).into() };
        if !fw.available { return self.info_card("fwupd not available".into(), vec![], String::new(), "Install fwupd to manage firmware: sudo dnf install fwupd".into()); }
        let n = fw.updates();
        let all: Element<'_, Msg> = if self.confirm.as_deref() == Some("dev:fwall") {
            row![self.danger_button("Confirm update", idle.then_some(Msg::Dev(DevMsg::UpdateAll))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6).into()
        } else { self.primary("Update all", (idle && n > 0).then_some(Msg::Dev(DevMsg::UpdateAll))) };
        let mut list = column![
            row![self.ghost("Refresh metadata", idle.then_some(Msg::Dev(DevMsg::RefreshFw)), self.col("subtext")), all].spacing(8),
        ].spacing(6);
        if self.confirm.as_deref() == Some("dev:fwall") { list = list.push(text(format!("Install {n} firmware update(s)? Keep laptops on AC power. Some updates are applied during the next reboot.")).size(12).color(self.col("warning"))); }
        let updatable: Vec<&FwupdDevice> = fw.devices.iter().filter(|d| d.updatable || d.has_update).collect();
        for d in &updatable {
            let mut badges = vec![if d.has_update { ("Update available".to_string(), self.col("warning")) } else { ("Up to date".to_string(), self.col("success")) }];
            if !d.vendor.is_empty() { badges.push((d.vendor.clone(), self.col("muted"))); }
            let mut meta = format!("Current version {}", if d.current_version.is_empty() { "unknown" } else { &d.current_version });
            if d.has_update { meta += &format!("   →   {}", d.available_version); }
            let key = format!("dev:fw:{}", d.device_id);
            let mut card = column![self.info_card(d.name.clone(), badges, meta, d.summary.clone())].spacing(4);
            if d.has_update && !d.device_id.is_empty() {
                card = card.push(if self.confirm.as_deref() == Some(key.as_str()) {
                    column![text(format!("Update firmware of {} from {} to {}? Keep laptops on AC power.", d.name, d.current_version, d.available_version)).size(12).color(self.col("warning")),
                        row![self.danger_button("Confirm update", idle.then_some(Msg::Dev(DevMsg::UpdateDevice(d.device_id.clone())))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6)].spacing(4).into()
                } else { self.primary("Update", idle.then_some(Msg::Dev(DevMsg::UpdateDevice(d.device_id.clone())))) });
            }
            list = list.push(card);
        }
        if updatable.is_empty() { list = list.push(self.info_card("No updatable devices".into(), vec![], String::new(), "fwupd found no devices with LVFS-updatable firmware.".into())); }
        let others: Vec<&str> = fw.devices.iter().filter(|d| !(d.updatable || d.has_update)).map(|d| d.name.as_str()).collect();
        if !others.is_empty() {
            let more = if others.len() > 12 { format!(" and {} more", others.len() - 12) } else { String::new() };
            list = list.push(text(format!("Not updatable through LVFS: {}{more}", others.iter().take(12).cloned().collect::<Vec<_>>().join(", "))).size(11).color(self.col("muted")));
        }
        scrollable(list.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 8.0, left: 0.0 })).height(Length::Fill).into()
    }

    fn pci_card<'a>(&self, d: &'a PciDevice) -> Element<'a, Msg> {
        let mut badges = vec![(format!("driver: {}", if d.driver.is_empty() { "none" } else { &d.driver }), if d.driver.is_empty() { self.col("muted") } else { self.col("success") })];
        let mut desc = String::new();
        if d.is_gpu() {
            let v = dev::gpu_vendor(&d.vendor_id, &d.description);
            badges.push((if v == "other" { "GPU".into() } else { v.to_uppercase() }, self.col("accent")));
            desc = dev::gpu_driver_advice(v, &d.driver).to_string();
        }
        let meta = format!("{}   ·   {}:{}   ·   {}", d.slot, d.vendor_id, d.device_id, d.class_name);
        let title = if self.compact() { crate::ui::ellipsize(&d.description, 46) } else { d.description.clone() };
        let body = column![self.info_card(title, badges, meta, desc), self.ghost("Details", Some(Msg::Dev(DevMsg::ShowPci(d.slot.clone()))), self.col("subtext"))].spacing(4);
        self.tip(body, &d.description)
    }

    fn usb_card<'a>(&self, d: &'a UsbDevice) -> Element<'a, Msg> {
        let dr = d.drivers.join(", ");
        let badges = vec![(format!("driver: {}", if dr.is_empty() { "none" } else { &dr }), if dr.is_empty() { self.col("muted") } else { self.col("success") })];
        let meta = format!("Bus {} Device {}   ·   {}:{}   ·   {}", d.bus, d.devnum, d.vendor_id, d.product_id, d.speed);
        column![self.info_card(d.name(), badges, meta, String::new()), self.ghost("Details", Some(Msg::Dev(DevMsg::ShowUsb(d.path.clone()))), self.col("subtext"))].spacing(4).into()
    }

    fn list_page(&self) -> Element<'_, Msg> {
        let Some(hw) = &self.devices.hw else { return text("Reading PCI and USB devices…").size(13).color(self.col("subtext")).into() };
        let mut list = column![].spacing(8);
        match &self.devices.key {
            Key::Gpu => {
                list = list.push(text("Graphics & drivers").size(14).color(self.col("text")));
                for d in hw.pci.iter().filter(|d| d.is_gpu()) { list = list.push(self.pci_card(d)); }
                let (badge, note) = match hw.secure_boot { None => (("Unknown / legacy BIOS", self.col("muted")), ""), Some(true) => (("Enabled", self.col("success")), "Only signed kernels and modules load. Out-of-tree drivers (akmod-nvidia, CachyOS kernel) need a MOK key enrolled."), Some(false) => (("Disabled", self.col("warning")), "") };
                list = list.push(self.info_card("Secure Boot".into(), vec![(badge.0.into(), badge.1)], String::new(), note.into()));
            }
            Key::Pci(cat) => { list = list.push(text(format!("PCI · {cat}")).size(14).color(self.col("text"))); for d in hw.pci.iter().filter(|d| !d.is_gpu() && &d.category() == cat) { list = list.push(self.pci_card(d)); } }
            Key::Usb(cat) => { list = list.push(text(format!("USB · {cat}")).size(14).color(self.col("text"))); for d in hw.usb.iter().filter(|d| &d.class_name() == cat) { list = list.push(self.usb_card(d)); } }
            Key::Audio => {
                list = list.push(text("Audio").size(14).color(self.col("text")));
                let server = if hw.audio_server.is_empty() { "pactl not available".to_string() } else { hw.audio_server.clone() };
                list = list.push(self.info_card("Sound server".into(), vec![(if hw.audio_server.to_lowercase().contains("pipewire") { "PipeWire".into() } else { "Audio".into() }, self.col("accent"))], String::new(), server));
                for c in &hw.audio_cards { list = list.push(self.info_card(c.name.clone(), vec![(c.driver.clone(), self.col("muted"))], format!("ALSA card {}   ·   id {}", c.index, c.card_id), String::new())); }
            }
            Key::Network => {
                list = list.push(text("Network interfaces").size(14).color(self.col("text")));
                for i in &hw.interfaces {
                    let up = i.state == "up";
                    let meta = format!("MAC {}   ·   driver {}{}", i.mac, if i.driver.is_empty() { "—" } else { &i.driver }, if i.speed.is_empty() { String::new() } else { format!("   ·   {}", i.speed) });
                    list = list.push(self.info_card(i.name.clone(), vec![(if i.state.is_empty() { "unknown".into() } else { i.state.clone() }, if up { self.col("success") } else { self.col("muted") }), ((if i.wireless { "Wi-Fi" } else { "Ethernet" }).into(), self.col("accent"))], meta, String::new()));
                }
                if hw.interfaces.is_empty() { list = list.push(text("No physical interfaces found").size(13).color(self.col("subtext"))); }
            }
            Key::Raw => {
                let body = if hw.lspci_raw.is_empty() { "lspci not available (sudo dnf install pciutils)".to_string() } else { hw.lspci_raw.clone() };
                list = list.push(text("Raw lspci -Dnnk").size(14).color(self.col("text")));
                list = list.push(self.card(text(body).size(11).font(iced::Font::MONOSPACE).color(self.col("text"))));
            }
            Key::Firmware => {}
        }
        scrollable(list.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 8.0, left: 0.0 })).height(Length::Fill).into()
    }

    fn prop_rows(&self, rows: Vec<(&'static str, String)>) -> Element<'_, Msg> {
        let mut c = column![].spacing(4);
        for (k, v) in rows.into_iter().filter(|(_, v)| !v.is_empty()) {
            let tint = if v == "Yes" { self.col("success") } else { self.col("text") };
            c = c.push(row![text(k).size(12).color(self.col("muted")).width(130), text(v).size(12).color(tint)].spacing(12));
        }
        self.card(c).into()
    }

    fn profile_card<'a>(&self, s: &'a ProfileState) -> Element<'a, Msg> {
        let p = dev::profile(s.id);
        let idle = !self.running();
        let mut badges = vec![];
        if s.installed { badges.push((format!("Installed {}", s.installed_version).trim().to_string(), self.col("success"))); }
        let mut meta = vec![if p.package.is_empty() { String::new() } else { format!("Package: {}", p.package) }, format!("Repository: {}", p.repository), format!("License: {}", p.license)];
        if !s.reason.is_empty() { meta.push(format!("⚠ {}", s.reason)); } else if !p.note.is_empty() { meta.push(p.note.into()); }
        let (ik, rk) = (format!("dev:pi:{:?}", s.id), format!("dev:pr:{:?}", s.id));
        let actions: Element<'_, Msg> = if self.confirm.as_deref() == Some(ik.as_str()) {
            column![text(format!("Install {} from {}?{}", p.title, p.repository, if p.note.is_empty() { String::new() } else { format!(" {}", p.note) })).size(12).color(self.col("warning")),
                row![self.danger_button("Confirm install", idle.then_some(Msg::Dev(DevMsg::ProfInstall(s.id)))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6)].spacing(4).into()
        } else if self.confirm.as_deref() == Some(rk.as_str()) {
            column![text(format!("Remove {}? The system falls back to the open-source driver after a reboot.", p.title)).size(12).color(self.col("warning")),
                row![self.danger_button("Confirm remove", idle.then_some(Msg::Dev(DevMsg::ProfRemove(s.id)))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(6)].spacing(4).into()
        } else {
            let install: Element<'_, Msg> = if s.installed { self.ghost("Installed", None, self.col("muted")) }
                else if !s.available || dev::profile_install(s.id).is_none() { self.tip(self.ghost("Install", None, self.col("muted")), if s.reason.is_empty() { "Not available" } else { &s.reason }) }
                else { self.primary("Install", idle.then_some(Msg::Dev(DevMsg::ProfInstall(s.id)))) };
            let remove: Element<'_, Msg> = if s.installed && dev::profile_remove(s.id).is_some() { self.ghost("Remove", idle.then_some(Msg::Dev(DevMsg::ProfRemove(s.id))), self.col("danger")) } else { self.ghost("Remove", None, self.col("muted")) };
            row![install, remove].spacing(8).into()
        };
        column![self.info_card(p.title.to_string(), badges, meta.into_iter().filter(|m| !m.is_empty()).collect::<Vec<_>>().join("\n"), p.description.to_string()), actions].spacing(4).into()
    }

    fn detail_page<'a>(&'a self, d: &'a Detail) -> Element<'a, Msg> {
        let mut c = column![row![self.ghost("← Back", Some(Msg::Dev(DevMsg::Back)), self.col("subtext"))]].spacing(10);
        match d {
            Detail::Pci(p) => {
                let det = self.devices.details.as_ref();
                let yn = |b: bool| if b { "Yes" } else { "No" }.to_string();
                let mut rows = vec![("Started", yn(!p.driver.is_empty())), ("Enabled", match det { None => "…".into(), Some(x) => x.enabled.map(yn).unwrap_or_else(|| "unknown".into()) }),
                    ("Driver", if p.driver.is_empty() { "none".into() } else { p.driver.clone() }), ("Driver Version", det.map(|x| x.driver_version.clone()).unwrap_or_else(|| "…".into())),
                    ("Bus ID", p.slot.clone()), ("Vendor ID", p.vendor_id.clone()), ("Device ID", p.device_id.clone()), ("Class", format!("{} [{}]", p.class_name, p.class_code)),
                    ("Subsystem", p.subsystem.clone()), ("Kernel modules", p.modules.clone()), ("Revision", p.revision.clone())];
                if let Some(x) = det { rows.push(("PCIe link", x.link.clone())); rows.push(("IOMMU group", x.iommu_group.clone())); }
                c = c.push(text(p.description.clone()).size(14).color(self.col("text"))).push(self.prop_rows(rows));
                if p.is_gpu() {
                    c = c.push(text("Available Profiles").size(14).color(self.col("text")));
                    match &self.devices.profiles {
                        None => c = c.push(text("Checking installed driver packages…").size(12).color(self.col("muted"))),
                        Some(ps) if ps.is_empty() => c = c.push(text("No driver profiles for this GPU vendor – Mesa drivers are built in.").size(12).color(self.col("muted"))),
                        Some(ps) => for s in ps { c = c.push(self.profile_card(s)); },
                    }
                }
            }
            Detail::Usb(u) => {
                let rows = vec![("Started", if u.drivers.is_empty() { "No".into() } else { "Yes".into() }), ("Drivers", if u.drivers.is_empty() { "none".into() } else { u.drivers.join(", ") }), ("Product", u.product.clone()), ("Manufacturer", u.manufacturer.clone()),
                    ("Vendor ID", u.vendor_id.clone()), ("Product ID", u.product_id.clone()), ("Class", format!("{} [{}]", u.class_name(), u.class_code)), ("Bus / Device", format!("{} / {}", u.bus, u.devnum)),
                    ("Speed", u.speed.clone()), ("USB version", u.usb_version.clone()), ("sysfs", format!("/sys/bus/usb/devices/{}", u.path))];
                c = c.push(text(u.name()).size(14).color(self.col("text"))).push(self.prop_rows(rows));
            }
        }
        scrollable(c.padding(iced::Padding { top: 0.0, right: 12.0, bottom: 8.0, left: 0.0 })).height(Length::Fill).into()
    }

    pub fn devices_page(&self) -> Element<'_, Msg> {
        let s = &self.devices;
        let status = if !s.loaded { "Reading firmware and hardware…".to_string() } else {
            let n = s.hw.as_ref().map(|h| h.pci.len() + h.usb.len()).unwrap_or(0);
            format!("{} PCI/USB devices  ·  {} firmware update(s)", n, s.fw.as_ref().map(|f| f.updates()).unwrap_or(0)) };
        let body: Element<'_, Msg> = match (&s.detail, &s.key) { (Some(d), _) => self.detail_page(d), (None, Key::Firmware) => self.firmware_page(), _ => self.list_page() };
        column![
            row![text(status).size(12).color(self.col("muted")), Space::new().width(Length::Fill), self.chip(crate::icons::Icon::Refresh, "Reload", Msg::Dev(DevMsg::Reload))].align_y(iced::Alignment::Center),
            row![self.nav(), body].spacing(10).height(Length::Fill),
        ].spacing(8).height(Length::Fill).into()
    }
}

//! Firmware (fwupd), PCI/GPU/USB/audio/network inventory and GPU driver profiles
//! (port of `syzygy.core.devices` + `driver_profiles`). fwupd actions are not wrapped in pkexec:
//! the fwupd daemon asks polkit for authorization itself. Driver installs (dnf) use pkexec.

use crate::cmd::{dnf_bin, run, which, Cmd};
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;


// ----------------------------------------------------------------------------- fwupd
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FwupdDevice {
    pub name: String,
    pub device_id: String,
    pub current_version: String,
    pub available_version: String,
    pub has_update: bool,
    pub summary: String,
    pub vendor: String,
    pub updatable: bool,
}

fn s(v: &serde_json::Value, keys: &[&str]) -> String {
    keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_str())).unwrap_or("").to_string()
}

pub fn parse_fwupd_json(raw: &str) -> Vec<FwupdDevice> {
    let Ok(data) = serde_json::from_str::<serde_json::Value>(raw) else { return vec![] };
    let items: Vec<serde_json::Value> = match &data {
        serde_json::Value::Array(a) => a.clone(),
        o => o.get("Devices").or_else(|| o.get("devices")).and_then(|d| d.as_array()).cloned().unwrap_or_default(),
    };
    items.iter().filter(|i| i.is_object()).map(|i| {
        let name = { let n = s(i, &["Name", "name"]); if n.is_empty() { "Unknown device".into() } else { n } };
        let version = s(i, &["Version", "version"]);
        let available = i.get("Releases").or_else(|| i.get("releases")).and_then(|r| r.as_array()).and_then(|r| r.first()).map(|r| s(r, &["Version", "version"])).unwrap_or_default();
        let flags: Vec<String> = i.get("Flags").or_else(|| i.get("flags")).and_then(|f| f.as_array()).map(|f| f.iter().filter_map(|x| x.as_str()).map(str::to_lowercase).collect()).unwrap_or_default();
        FwupdDevice { name, device_id: s(i, &["DeviceId", "device_id"]), has_update: !available.is_empty() && available != version,
            current_version: version, available_version: available, summary: s(i, &["Summary"]), vendor: s(i, &["Vendor"]), updatable: flags.iter().any(|f| f == "updatable") }
    }).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirmwareReport { pub available: bool, pub devices: Vec<FwupdDevice> }

impl FirmwareReport { pub fn updates(&self) -> usize { self.devices.iter().filter(|d| d.has_update).count() } }

/// `refresh_metadata`: run a normal (non-forced) `fwupdmgr refresh` first so the update list is
/// current. fwupdmgr skips the download itself when the metadata is still fresh; offline or a
/// declined authorization is not an error – we then simply use the cached metadata.
pub fn get_firmware_report(refresh_metadata: bool) -> FirmwareReport {
    if !which("fwupdmgr") { return FirmwareReport::default(); }
    if refresh_metadata { let _ = run(&["fwupdmgr", "refresh"], Duration::from_secs(90)); }
    let devices = { let o = run(&["fwupdmgr", "get-devices", "--json"], Duration::from_secs(60)); if o.stdout.trim().is_empty() { vec![] } else { parse_fwupd_json(&o.stdout) } };
    // Exit 2 means "no updates available" – not an error.
    let upd = run(&["fwupdmgr", "get-updates", "--json"], Duration::from_secs(60));
    let updates: Vec<FwupdDevice> = if upd.stdout.trim_start().starts_with(['{', '[']) { parse_fwupd_json(&upd.stdout).into_iter().filter(|d| d.has_update).collect() } else { vec![] };
    let mut merged: Vec<FwupdDevice> = devices.iter().map(|d| updates.iter().find(|u| u.device_id == d.device_id).cloned().unwrap_or_else(|| d.clone())).collect();
    for u in &updates { if !devices.iter().any(|d| d.device_id == u.device_id) { merged.push(u.clone()); } }
    merged.sort_by_key(|d| (!d.has_update, !d.updatable, d.name.to_lowercase()));
    FirmwareReport { available: true, devices: merged }
}

// --no-reboot-check / --no-unreported-check avoid interactive prompts (there is no TTY).
const NONINTERACTIVE: [&str; 2] = ["--no-unreported-check", "--no-reboot-check"];
pub fn cmd_fwupd_refresh() -> Cmd { Cmd::user(&["fwupdmgr", "refresh", "--force"]) }
pub fn cmd_fwupd_update() -> Cmd { Cmd::user(&[&["fwupdmgr", "update", "-y"][..], &NONINTERACTIVE].concat()) }
pub fn cmd_fwupd_update_device(id: &str) -> Cmd { Cmd::user(&[&["fwupdmgr", "update", "-y"][..], &NONINTERACTIVE, &[id]].concat()) }

// ----------------------------------------------------------------------------- PCI
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PciDevice {
    pub slot: String,
    pub class_name: String,
    pub class_code: String,
    pub description: String,
    pub vendor_id: String,
    pub device_id: String,
    pub revision: String,
    pub subsystem: String,
    pub driver: String,
    pub modules: String,
}

impl PciDevice {
    pub fn category(&self) -> String { if self.class_name.is_empty() { format!("PCI Class {}", self.class_code) } else { self.class_name.clone() } }
    pub fn is_gpu(&self) -> bool { self.class_code.starts_with("03") }
}

fn re(cell: &'static OnceLock<Regex>, p: &str) -> &'static Regex { cell.get_or_init(|| Regex::new(p).unwrap()) }
fn slot_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); re(&R, r"(?i)^[0-9a-f]{2,4}:[0-9a-f]{2}[:.][0-9a-f]") }
fn head_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); re(&R, r"^(\S+)\s+(.+?)\s+\[([0-9a-fA-F]{4})\]:\s+(.*)$") }
fn ids_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); re(&R, r"\[([0-9a-fA-F]{4}):([0-9a-fA-F]{4})\]") }
fn rev_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); re(&R, r"\s*\(rev ([0-9a-fA-F]+)\)\s*$") }

fn pci_blocks(out: &str) -> Vec<Vec<&str>> {
    let mut blocks: Vec<Vec<&str>> = vec![];
    for line in out.lines() {
        if slot_re().is_match(line) { blocks.push(vec![line]); }
        else if let Some(b) = blocks.last_mut() { if !line.trim().is_empty() { b.push(line); } }
    }
    blocks
}

/// Parse `lspci -Dnnk` (also output without -D).
pub fn parse_pci_devices(out: &str) -> Vec<PciDevice> {
    pci_blocks(out).into_iter().filter_map(|block| {
        let m = head_re().captures(block[0])?;
        let (mut slot, class_name, class_code, mut rest) = (m[1].to_string(), m[2].trim().to_string(), m[3].to_lowercase(), m[4].to_string());
        let mut revision = String::new();
        if let Some(r) = rev_re().captures(&rest) { revision = r[1].to_string(); let at = r.get(0).unwrap().start(); rest.truncate(at); }
        let (mut vendor_id, mut device_id) = (String::new(), String::new());
        if let Some(c) = ids_re().captures_iter(&rest).last() {
            vendor_id = c[1].to_lowercase(); device_id = c[2].to_lowercase();
            let at = c.get(0).unwrap().start();
            rest.truncate(at);
        }
        let (mut driver, mut modules, mut subsystem) = (String::new(), String::new(), String::new());
        for line in &block[1..] {
            let (k, v) = line.trim().split_once(':').map(|(k, v)| (k, v.trim())).unwrap_or(("", ""));
            match k { "Kernel driver in use" => driver = v.into(), "Kernel modules" => modules = v.into(), "Subsystem" => subsystem = ids_re().replace_all(v, "").trim().into(), _ => {} }
        }
        if slot.matches(':').count() == 1 { slot = format!("0000:{slot}"); }
        Some(PciDevice { slot, class_name, class_code, description: rest.trim().into(), vendor_id, device_id, revision, subsystem, driver, modules })
    }).collect()
}

pub fn get_lspci() -> String { if which("lspci") { run(&["lspci", "-Dnnk"], Duration::from_secs(15)).stdout } else { String::new() } }

fn read(path: &Path) -> String { std::fs::read_to_string(path).map(|s| s.trim().to_string()).unwrap_or_default() }

pub fn module_version(module: &str) -> String {
    if module.is_empty() { return String::new(); }
    let v = read(&Path::new("/sys/module").join(module).join("version"));
    if !v.is_empty() { return v; }
    if which("modinfo") { let o = run(&["modinfo", "-F", "version", module], Duration::from_secs(5)); if !o.stdout.trim().is_empty() { return o.stdout.trim().into(); } }
    if Path::new("/sys/module").join(module).exists() { format!("in-kernel ({})", read(Path::new("/proc/sys/kernel/osrelease"))) } else { String::new() }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PciDetails { pub enabled: Option<bool>, pub driver_version: String, pub iommu_group: String, pub link: String, pub numa_node: String }

pub fn get_pci_details(d: &PciDevice) -> PciDetails {
    let base = Path::new("/sys/bus/pci/devices").join(&d.slot);
    let enable = read(&base.join("enable"));
    let iommu = std::fs::canonicalize(base.join("iommu_group")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
    let (speed, width) = (read(&base.join("current_link_speed")), read(&base.join("current_link_width")));
    let numa = read(&base.join("numa_node"));
    PciDetails { enabled: if enable.is_empty() { None } else { Some(enable == "1") }, driver_version: module_version(&d.driver), iommu_group: iommu,
        link: if !speed.is_empty() && !width.is_empty() && width != "0" { format!("{speed} x{width}") } else { String::new() },
        numa_node: if numa.is_empty() || numa == "-1" { String::new() } else { numa } }
}

pub fn gpu_vendor(vendor_id: &str, description: &str) -> &'static str {
    let (vid, d) = (vendor_id.to_lowercase(), description.to_lowercase());
    if vid == "10de" || d.contains("nvidia") { "nvidia" } else if vid == "1002" || d.contains("amd") || d.contains("ati ") { "amd" } else if vid == "8086" || d.contains("intel") { "intel" } else { "other" }
}

pub fn gpu_driver_advice(vendor: &str, driver: &str) -> &'static str {
    match (vendor, driver) {
        ("nvidia", "nvidia") => "Proprietary NVIDIA driver active.",
        ("nvidia", "nouveau") => "Using the open-source nouveau driver. For gaming/CUDA install the proprietary driver (RPM Fusion akmod-nvidia, or NVIDIA's official .run installer – planned).",
        ("nvidia", _) => "No NVIDIA kernel driver bound.",
        ("amd", "amdgpu") => "amdgpu (Mesa) is the right driver.",
        ("intel", _) => "Intel graphics use Mesa (i915/xe) – nothing to install.",
        _ => "",
    }
}

// ----------------------------------------------------------------------------- USB
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsbDevice { pub path: String, pub bus: String, pub devnum: String, pub vendor_id: String, pub product_id: String, pub manufacturer: String, pub product: String, pub class_code: String, pub speed: String, pub usb_version: String, pub drivers: Vec<String> }

pub fn usb_class_name(code: &str) -> String {
    match code { "01" => "Audio", "02" => "Communications", "03" => "HID (Human Interface Device)", "05" => "Physical", "06" => "Imaging", "07" => "Printer", "08" => "Mass Storage", "09" => "Hub", "0a" => "CDC Data", "0b" => "Smart Card", "0d" => "Content Security", "0e" => "Video", "0f" => "Personal Healthcare", "10" => "Audio/Video", "11" => "Billboard", "dc" => "Diagnostic", "e0" => "Wireless Controller", "ef" => "Miscellaneous", "fe" => "Application Specific", "ff" => "Vendor Specific", other => return format!("USB Class {}", other.to_uppercase()) }.to_string()
}

impl UsbDevice {
    pub fn class_name(&self) -> String { usb_class_name(&self.class_code) }
    pub fn name(&self) -> String {
        let l = [self.manufacturer.as_str(), self.product.as_str()].iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" ");
        if l.is_empty() { format!("USB device {}:{}", self.vendor_id, self.product_id) } else { l }
    }
}

pub fn list_usb_devices() -> Vec<UsbDevice> {
    let root = Path::new("/sys/bus/usb/devices");
    let Ok(rd) = std::fs::read_dir(root) else { return vec![] };
    let mut names: Vec<String> = rd.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    let mut out = vec![];
    for name in names.iter().filter(|n| !n.contains(':') && !n.starts_with("usb")) {
        let e = root.join(name);
        let vendor = read(&e.join("idVendor")).to_lowercase();
        if vendor.is_empty() { continue; }
        let prefix = format!("{name}:");
        let ifaces: Vec<_> = names.iter().filter(|n| n.starts_with(&prefix)).map(|n| root.join(n)).collect();
        let classes: Vec<String> = ifaces.iter().map(|i| read(&i.join("bInterfaceClass")).to_lowercase()).collect();
        let mut drivers: Vec<String> = ifaces.iter().filter_map(|i| std::fs::canonicalize(i.join("driver")).ok()).filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
        drivers.sort(); drivers.dedup();
        let mut class = read(&e.join("bDeviceClass")).to_lowercase();
        if matches!(class.as_str(), "" | "00" | "ef") {
            class = classes.iter().find(|c| !c.is_empty() && *c != "09").or_else(|| classes.first()).cloned().unwrap_or_else(|| "00".into());
        }
        let speed = read(&e.join("speed"));
        out.push(UsbDevice { path: name.clone(), bus: read(&e.join("busnum")), devnum: read(&e.join("devnum")), vendor_id: vendor, product_id: read(&e.join("idProduct")).to_lowercase(), manufacturer: read(&e.join("manufacturer")), product: read(&e.join("product")), class_code: class,
            speed: if speed.is_empty() { String::new() } else { format!("{speed} Mb/s") }, usb_version: read(&e.join("version")), drivers });
    }
    out
}

// ----------------------------------------------------------------------------- audio / network
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioCard { pub index: String, pub card_id: String, pub driver: String, pub name: String }

pub fn parse_asound_cards(text: &str) -> Vec<AudioCard> {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = re(&R, r"^\s*(\d+)\s+\[([^\]]+)\]:\s*(\S+)\s+-\s+(.*)$");
    text.lines().filter_map(|l| r.captures(l).map(|c| AudioCard { index: c[1].into(), card_id: c[2].trim().into(), driver: c[3].into(), name: c[4].trim().into() })).collect()
}

pub fn audio_server() -> String {
    if !which("pactl") { return String::new(); }
    run(&["pactl", "info"], Duration::from_secs(5)).stdout.lines().find_map(|l| l.strip_prefix("Server Name:").map(|v| v.trim().to_string())).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetInterface { pub name: String, pub mac: String, pub state: String, pub driver: String, pub wireless: bool, pub speed: String }

pub fn list_net_interfaces() -> Vec<NetInterface> {
    let root = Path::new("/sys/class/net");
    let Ok(rd) = std::fs::read_dir(root) else { return vec![] };
    let mut names: Vec<String> = rd.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names.into_iter().filter(|n| n != "lo" && root.join(n).join("device").exists()).map(|n| {
        let e = root.join(&n);
        let speed = read(&e.join("speed"));
        NetInterface { mac: read(&e.join("address")), state: read(&e.join("operstate")),
            driver: std::fs::canonicalize(e.join("device/driver")).ok().and_then(|p| p.file_name().map(|x| x.to_string_lossy().into_owned())).unwrap_or_default(),
            wireless: e.join("wireless").exists() || e.join("phy80211").exists(),
            speed: if speed.is_empty() || speed.starts_with('-') { String::new() } else { format!("{speed} Mb/s") }, name: n }
    }).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HardwareReport { pub pci: Vec<PciDevice>, pub usb: Vec<UsbDevice>, pub audio_cards: Vec<AudioCard>, pub audio_server: String, pub interfaces: Vec<NetInterface>, pub lspci_raw: String, pub secure_boot: Option<bool> }

pub fn get_hardware_report() -> HardwareReport {
    let raw = get_lspci();
    HardwareReport { pci: parse_pci_devices(&raw), usb: list_usb_devices(), audio_cards: parse_asound_cards(&read(Path::new("/proc/asound/cards"))), audio_server: audio_server(),
        interfaces: list_net_interfaces(), secure_boot: crate::tweaks::secure_boot(), lspci_raw: raw }
}

// ----------------------------------------------------------------------------- driver profiles
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileId { NvidiaAkmod, NvidiaRun, MesaFreeworld, IntelMedia }

pub struct DriverProfile {
    pub id: ProfileId,
    pub title: &'static str,
    pub vendor: &'static str,
    /// Package whose presence means "installed".
    pub package: &'static str,
    pub repository: &'static str,
    pub license: &'static str,
    pub description: &'static str,
    /// "rpmfusion-free" | "rpmfusion-nonfree" | ""
    pub requires_repo: &'static str,
    pub note: &'static str,
    pub planned: bool,
}

pub const PROFILES: [DriverProfile; 4] = [
    DriverProfile { id: ProfileId::NvidiaAkmod, title: "NVIDIA proprietary driver (akmod)", vendor: "nvidia", package: "akmod-nvidia", repository: "RPM Fusion (Nonfree)", license: "proprietary",
        description: "Kernel module rebuilt automatically for every new kernel, plus CUDA/NVENC userspace (xorg-x11-drv-nvidia-cuda).", requires_repo: "rpmfusion-nonfree", planned: false,
        note: "After installing, wait until `modinfo -F version nvidia` prints a version (the module builds in the background, ~5 min) before rebooting. With Secure Boot enabled the akmods key must be enrolled with mokutil." },
    DriverProfile { id: ProfileId::NvidiaRun, title: "NVIDIA official .run installer", vendor: "nvidia", package: "", repository: "nvidia.com", license: "proprietary",
        description: "Install the driver straight from NVIDIA's .run package (newest releases, independent of RPM Fusion). Use the Nvidia Headers tweak to prepare the build dependencies.", requires_repo: "", planned: true, note: "Planned for a future Syzygy release." },
    DriverProfile { id: ProfileId::MesaFreeworld, title: "Mesa VA-API freeworld (HW video decode)", vendor: "amd", package: "mesa-va-drivers-freeworld", repository: "RPM Fusion (Free)", license: "MIT",
        description: "Replaces Fedora's mesa-va-drivers with the build that includes H.264/HEVC hardware decoding for AMD GPUs.", requires_repo: "rpmfusion-free", planned: false, note: "" },
    DriverProfile { id: ProfileId::IntelMedia, title: "Intel media driver (full codecs)", vendor: "intel", package: "intel-media-driver", repository: "RPM Fusion (Nonfree)", license: "MIT",
        description: "Full-featured iHD VA-API driver for Broadwell and newer, replacing Fedora's codec-limited libva-intel-media-driver.", requires_repo: "rpmfusion-nonfree", planned: false, note: "" },
];

pub fn profile_install(id: ProfileId) -> Option<Cmd> {
    let d = dnf_bin();
    Some(match id {
        ProfileId::NvidiaAkmod => Cmd::root(&[d, "install", "-y", "akmod-nvidia", "xorg-x11-drv-nvidia-cuda"]),
        ProfileId::MesaFreeworld => Cmd::root(&[d, "swap", "-y", "mesa-va-drivers", "mesa-va-drivers-freeworld"]),
        ProfileId::IntelMedia => Cmd::root(&[d, "swap", "-y", "libva-intel-media-driver", "intel-media-driver", "--allowerasing"]),
        ProfileId::NvidiaRun => return None,
    })
}

pub fn profile_remove(id: ProfileId) -> Option<Cmd> {
    let d = dnf_bin();
    Some(match id {
        ProfileId::NvidiaAkmod => Cmd::root(&[d, "remove", "-y", "akmod-nvidia", "xorg-x11-drv-nvidia-cuda", "xorg-x11-drv-nvidia"]),
        ProfileId::MesaFreeworld => Cmd::root(&[d, "swap", "-y", "mesa-va-drivers-freeworld", "mesa-va-drivers"]),
        ProfileId::IntelMedia => Cmd::root(&[d, "swap", "-y", "intel-media-driver", "libva-intel-media-driver", "--allowerasing"]),
        ProfileId::NvidiaRun => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileState { pub id: ProfileId, pub installed: bool, pub installed_version: String, pub available: bool, pub reason: String }

pub fn profile_states(vendor: &str) -> Vec<ProfileState> {
    let wanted: Vec<&DriverProfile> = PROFILES.iter().filter(|p| p.vendor == vendor).collect();
    let mut names: Vec<&str> = vec!["rpmfusion-free-release", "rpmfusion-nonfree-release"];
    names.extend(wanted.iter().map(|p| p.package).filter(|p| !p.is_empty()));
    let o = run(&[&["rpm", "-q", "--qf", "%{NAME}\t%{VERSION}\n"][..], &names].concat(), Duration::from_secs(15));
    let versions: Vec<(&str, &str)> = o.stdout.lines().filter_map(|l| l.split_once('\t')).map(|(n, v)| (n, v.trim())).collect();
    let has = |n: &str| versions.iter().any(|(x, _)| *x == n);
    wanted.iter().map(|p| {
        let installed = !p.package.is_empty() && has(p.package);
        let (mut available, mut reason) = (true, String::new());
        if p.planned { available = false; reason = p.note.into(); }
        else if !p.requires_repo.is_empty() && !has(&format!("{}-release", p.requires_repo)) { available = installed; reason = format!("Requires {} – enable it in the Repos tab.", p.repository); }
        ProfileState { id: p.id, installed, installed_version: versions.iter().find(|(n, _)| *n == p.package).map(|(_, v)| v.to_string()).unwrap_or_default(), available, reason }
    }).collect()
}

pub fn profile(id: ProfileId) -> &'static DriverProfile { PROFILES.iter().find(|p| p.id == id).expect("registered") }

#[cfg(test)]
mod tests {
    use super::*;

    const LSPCI: &str = "0000:0a:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 21 [Radeon RX 6900 XT] [1002:73bf] (rev c0)\n\tSubsystem: Sapphire [1da2:e438]\n\tKernel driver in use: amdgpu\n\tKernel modules: amdgpu\n0000:00:14.0 USB controller [0c03]: AMD Starship USB 3.0 Host Controller [1022:149c]\n\tKernel driver in use: xhci_hcd\n";

    #[test]
    fn parses_lspci_with_ids_revision_and_driver() {
        let d = parse_pci_devices(LSPCI);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].slot.as_str(), d[0].class_code.as_str(), d[0].vendor_id.as_str(), d[0].device_id.as_str(), d[0].revision.as_str()), ("0000:0a:00.0", "0300", "1002", "73bf", "c0"));
        assert_eq!(d[0].description, "Advanced Micro Devices, Inc. [AMD/ATI] Navi 21 [Radeon RX 6900 XT]");
        assert!(d[0].is_gpu() && d[0].driver == "amdgpu" && d[0].subsystem == "Sapphire");
        assert!(!d[1].is_gpu() && d[1].category() == "USB controller");
        assert_eq!(gpu_vendor(&d[0].vendor_id, &d[0].description), "amd");
        assert_eq!(parse_pci_devices("0a:00.0 VGA compatible controller [0300]: NVIDIA Corp X [10de:2684]\n")[0].slot, "0000:0a:00.0");
    }

    #[test]
    fn fwupd_json_parsing() {
        let j = r#"{"Devices":[{"Name":"UEFI dbx","DeviceId":"abc","Version":"1","Flags":["updatable"],"Releases":[{"Version":"2"}]},{"Name":"SSD","DeviceId":"d","Version":"5","Flags":[]}]}"#;
        let d = parse_fwupd_json(j);
        assert_eq!(d.len(), 2);
        assert!(d[0].has_update && d[0].updatable && d[0].available_version == "2");
        assert!(!d[1].has_update && !d[1].updatable);
        assert!(parse_fwupd_json("garbage").is_empty());
    }

    #[test]
    fn fwupd_actions_are_not_wrapped_in_pkexec_and_non_interactive() {
        for c in [cmd_fwupd_refresh(), cmd_fwupd_update(), cmd_fwupd_update_device("abc")] { assert!(!c.pkexec); }
        assert!(cmd_fwupd_update().argv.contains(&"--no-reboot-check".to_string()));
        assert_eq!(cmd_fwupd_update_device("abc").argv.last().unwrap(), "abc");
    }

    #[test]
    fn driver_profiles_need_root_and_have_no_nvidia_repo_side_effects() {
        for id in [ProfileId::NvidiaAkmod, ProfileId::MesaFreeworld, ProfileId::IntelMedia] {
            assert!(profile_install(id).unwrap().pkexec && profile_remove(id).unwrap().pkexec, "{id:?}");
        }
        assert!(profile_install(ProfileId::NvidiaRun).is_none() && profile(ProfileId::NvidiaRun).planned);
        assert!(profile_remove(ProfileId::NvidiaAkmod).unwrap().argv.contains(&"remove".to_string()));
        for p in PROFILES.iter().filter(|p| !p.planned) { assert!(!p.requires_repo.is_empty()); }
    }

    #[test]
    fn audio_and_misc_parsing() {
        let c = parse_asound_cards(" 0 [Generic       ]: HDA-Intel - HD-Audio Generic\n                      HD-Audio Generic at 0xfcc00000 irq 77\n 1 [Nvidia         ]: HDA-Intel - HDA NVidia\n");
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].index.as_str(), c[0].card_id.as_str(), c[0].driver.as_str(), c[0].name.as_str()), ("0", "Generic", "HDA-Intel", "HD-Audio Generic"));
        assert_eq!(usb_class_name("09"), "Hub");
        assert_eq!(usb_class_name("42"), "USB Class 42");
        assert!(gpu_driver_advice("nvidia", "nouveau").contains("nouveau"));
    }
}

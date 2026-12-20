//! Syzygy core (Rust): everything the UI needs that is not drawing.
//!
//! Each module is a port of a pure-Python counterpart and is tested against the same cases:
//! `design` ↔ `syzygy.design`, `desktop_blur` ↔ `syzygy.core.desktop_blur`,
//! `progress` ↔ `syzygy.core.progress`.

pub mod cmd;
pub mod glob;
pub mod initramfs;
pub mod design;
pub mod desktop_blur;
#[cfg(feature = "dnf5daemon")]
pub mod dnf5d;
pub mod devices;
pub mod selfupdate;
pub mod flatpak;
pub mod fpm;
pub mod installed;
pub mod kernels;
pub mod maintenance;
pub mod repos;
pub mod tweaks;
pub mod models;
pub mod progress;
pub mod search;
pub mod terra;
pub mod updates;

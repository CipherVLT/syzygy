# Syzygy – Rust workspace

| Crate | What |
|-------|------|
| `core` | Toolkit-neutral logic, ported from the Python `core/` and tested against the same cases: design tokens, compositor-blur detection (mangowm, Hyprland …), progress parsing, and a read-only `dnf5daemon-server` client (`dnf5daemon` feature). |
| `app` | The new UI on **iced**, binary `syzygy`. All tabs are ported: Search, Installed, Updates, Flatpak, Maintenance, Repos, Kernels, Devices, FPM and Tweaks. |

```bash
sudo dnf install dnf5daemon-server        # data source for the Updates tab
cd rust
cargo run --release -p syzygy-app          # first build takes a few minutes
cargo test                                 # core ports + icon checks
```

Every change (install, remove, update) runs in one shared activity panel: RPM transactions via
`pkexec dnf5 …`, Flatpak directly (it has its own polkit helper). Removal asks for a second click
to confirm, protected packages and the running kernel are locked. Updates lists RPM (D-Bus
daemon, falling back to `dnf check-update`) plus Flatpak updates, with reboot-needed badges.

Appearance: dark/light via the chip top right (remembered in `~/.config/syzygy/scheme`).
Glass is always on; the window is created translucent and `core::desktop_blur` decides whether
the compositor blurs it (mangowm `blur=1`, Hyprland) or whether a near-opaque tint is used.
Overrides: `SYZYGY_SCHEME=light|dark`, `SYZYGY_BACKDROP=compositor|none`.

## Install and update

```bash
rust/packaging/install.sh            # system-wide: /usr/local/bin, app grid entry, icon
rust/packaging/install.sh --user     # per-user (~/.local), no root at all
rust/packaging/install.sh --uninstall
```

Building always runs as you; only copying the finished files into `/usr/local` goes through
`pkexec`. An existing Python launcher is kept as `syzygy-python`.

**Maintenance → Update Syzygy** compares the installed commit with the newest `main`, asks for
confirmation, builds the new version as you (`syzygy-self-update build`, needs `cargo`) and installs
the single binary (`syzygy-self-update install`, through pkexec unless the install directory is
yours). Restart Syzygy afterwards. A `cargo run` build shows "Development build" and does not
self-update. `syzygy --version` prints the version and commit.

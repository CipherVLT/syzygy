# Syzygy

A modern package and system manager for Fedora Linux, written in Rust with [iced](https://iced.rs).

![Syzygy search tab](docs/screenshots/search.png)

Built for [Perihelion Linux](https://github.com/CipherVLT) and works on any recent Fedora.

| Tab | What it does |
|-----|--------------|
| Search | Find and install RPM and Flatpak packages |
| Installed | Browse and remove what is installed (protected packages and the running kernel are locked) |
| Updates | One list for RPM and Flatpak updates, refreshes metadata first, kernel and initramfs handling |
| Flatpak | Flatpak apps and runtimes |
| Maintenance | Cache, autoremove, RPM database, initramfs, GRUB, journal, unused Flatpak runtimes, and **Update Syzygy** |
| Repos | Fedora, RPM Fusion, Terra, Flathub and COPR repositories |
| Kernels | Installed kernels, set default, remove, install latest |
| Devices | Firmware (fwupd), GPU/PCI/USB/audio/network inventory, GPU driver profiles |
| FPM | Flatpak remotes, install from file, per-app permissions |
| Tweaks | DNF speed, codecs, gaming runtime, ProtonUp, CachyOS repo, NVIDIA headers |

Anything that changes the system shows what it will do first and asks for confirmation. Privileged
steps run through `pkexec`; Syzygy never uses raw `sudo`.

## Install

Needs Rust (`sudo dnf install cargo`) and polkit.

```bash
git clone https://github.com/CipherVLT/syzygy && cd syzygy
rust/packaging/install.sh            # system-wide (asks for your password only to copy files)
rust/packaging/install.sh --user     # per-user under ~/.local, no root at all
rust/packaging/install.sh --uninstall
```

`make install`, `make install-user` and `make uninstall` do the same. Settings live in
`~/.config/syzygy` and survive uninstalling.

## Run from source

```bash
cd rust && cargo run --release -p syzygy-app
cargo test                            # from rust/
```

## Update

Open **Maintenance → Update Syzygy**. It compares your installed commit with the newest `main`,
builds the new version as your user, and installs it (through `pkexec` when the install directory
is system-wide). Restart Syzygy afterwards. From a source checkout: `git pull` and run again.

## Layout

- `rust/core` – toolkit-independent logic with unit tests (dnf, flatpak, fwupd, kernels, tweaks …)
- `rust/app` – the iced UI
- `rust/packaging` – installer, self-updater, `.desktop` file and icon

See `rust/README.md` for developer notes. Licensed under the terms in `LICENSE`.

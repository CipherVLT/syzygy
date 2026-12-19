# Syzygy

Modern package & system manager for Fedora Linux.

Built with **Python 3.11+** and **PySide6**.



## Features

| Tab | Description |
|-----|-------------|
| **Search** | Search & install RPM + Flatpak packages |
| **Installed** | Browse installed packages, user-installed filter |
| **Updates** | Check & apply RPM / Flatpak updates |
| **Flatpak** | Manage apps & runtimes, remove unused |
| **Maintenance** | Autoremove, clean cache, rebuild RPM DB, regenerate initramfs |
| **Repos** | Enable/disable repos, RPM Fusion, Flathub, COPR |
| **Kernels** | List kernels, set default, remove, upgrade |
| **Devices** | fwupd firmware updates + PCI hardware summary |
| **FPM** | Flatpak remotes, local bundles, permission overrides |
| **Tweaks** | DNF speed, codecs, Gaming Meta, ProtonUp-Qt, CachyOS, Hyprland |

## System Dependencies (Fedora)

```bash
sudo dnf install python3-pyside6 polkit flatpak fwupd grubby dracut
```

## Quick Start

```bash
git clone https://github.com/CipherVLT/syzygy.git
cd syzygy
./build.sh          # installs system-wide (asks for your sudo password once)
syzygy              # or launch "Syzygy" from your app launcher
```

No git yet (fresh install)? Download the source archive instead:

```bash
curl -L https://github.com/CipherVLT/syzygy/archive/main.tar.gz | tar xz
cd syzygy-main && ./build.sh
```

After installing, the cloned folder is no longer needed: Syzygy lives in `/opt/syzygy`
with a launcher in `/usr/local/bin` and a desktop entry + icon in `/usr/local/share`.

**Updating** – no `git pull` required:

- In the app: **Maintenance → Syzygy → Update Syzygy** (shows when a newer version exists,
  offers a restart afterwards), or
- in a terminal: `sudo syzygy-update` (latest `main`), `sudo syzygy-update v0.3.0` (a tag).

**Other options**

| Command | What it does |
|---|---|
| `./build.sh --run` | install, then launch |
| `./build.sh --update` | same as `sudo syzygy-update` |
| `./build.sh --uninstall` | remove everything except your settings (`~/.config/Syzygy`) |
| `./build.sh --dev [--run]` | developer mode: editable install into `./.venv`, no sudo |

`make install`, `make run`, `make update`, `make uninstall`, `make dev`, `make dev-run`,
`make clean` wrap the same commands.

If Qt reports it cannot load the `xcb` platform plugin on X11, install
`sudo dnf install xcb-util-cursor`.

## Appearance

Click the **◐** pill (top right) to pick System, Light or Dark. The glass effect is always on; the table below is how it works underneath:

| Axis | Options | Meaning |
|------|---------|---------|
| Colour scheme | System · Light · Dark | System follows the desktop's light/dark setting |
| Material | Solid · Translucent | Translucent is the "glass" effect – it works with Light *and* Dark |
| Backdrop | Auto · Compositor blur · None | Who blurs what is behind the window |

A Wayland app cannot blur the desktop itself – only the compositor can. **Auto** checks whether
yours already does and, if so, lets it do the only blur (Syzygy's cards stay light washes, never
a second blur). If it can't tell, Syzygy uses a nearly opaque tint instead.
Detected today: **mangowm/mangowc** (`blur=` and `noblur` window rules in
`~/.config/mango/config.conf`), **Hyprland** (`hyprctl`), GNOME (no blur). KDE/sway/niri report
"unknown" – pick *Compositor blur* manually there if your setup blurs Syzygy (app-id `syzygy`).

Dialogs, menus and tooltips are always opaque, so two translucent windows never stack.
The window's material is fixed when it is created: Translucent → Solid applies instantly,
Solid → Translucent after a restart.

All colours live in one file, `src/syzygy/design/tokens.toml`, written so a future non-Qt UI can
read it too (the file documents the resolution algorithm).

Overrides: `SYZYGY_SCHEME=light|dark|system`, `SYZYGY_MATERIAL=solid|translucent`,
`SYZYGY_BACKDROP=auto|compositor|none`; `SYZYGY_GLASS=0` is the old shortcut for Solid.
Upgrading from v0.3: Glass → Dark + Translucent, Mocha → Dark + Solid, Latte → Light + Solid.

Shortcuts: `Ctrl+F` search · `F5` refresh tab · `Alt+1…0` jump to tab ·
`Ctrl+Tab` / `Ctrl+PgDn` next tab · `Ctrl+Q` quit.

## Notes

- **Gaming Meta** installs Steam, Lutris, GameMode, MangoHud, Gamescope, Protontricks and Wine
  *plus* the runtime they need on Wayland: `xrandr` (Lutris won't start without it),
  XWayland, Vulkan loader + Mesa Vulkan/DRI (64- and 32-bit), `vulkan-tools`, `cabextract`,
  `unzip`, and best-effort `7zip` / 32-bit GameMode + MangoHud. If the apps are installed but
  runtime pieces are missing, the card shows **Complete install**. Prefer a sandboxed
  Lutris? `flatpak install flathub net.lutris.Lutris`.
- **Closing during a transaction**: choose *Close when finished* – Syzygy hides and quits by
  itself when DNF is done. *Quit now* closes DNF's output pipe and can interrupt it.

## Tests

```bash
python3 -m pip install pytest   # or: pip install -e '.[dev]'
make test                       # = python3 -m pytest -q
```

Core tests need no Qt; worker tests run when PySide6 is installed (e.g. inside `.venv`).

## Architecture

```
src/syzygy/
├── core/          # Pure logic (no Qt) – dnf, flatpak, kernels, etc.
├── workers/       # QRunnable + Signals (non-blocking)
└── ui/
    ├── widgets/   # Reusable dialogs (TaskDialog)
    └── tabs/      # One file per tab
```

- All privileged actions use `pkexec` (PolicyKit)
- UI never blocks – long commands run in `QThreadPool`
- Catppuccin Mocha dark theme

## Project Status

- **All 10 tabs implemented** – every system call runs off the UI thread; privileged RPM/boot
  actions go through `pkexec`, Flatpak and fwupd use their own polkit policies.
- **Core backend** (`syzygy.core`): pure Python, no Qt – unit-testable.
- **Shared UI**: `BasePage` (lazy loading, background queries, one-transaction-at-a-time),
  `TaskDialog` with live output, `PackageCard`, `ActionCard`, Catppuccin Mocha/Latte themes.
- Shortcuts: `Ctrl+F` search, `F5` refresh current tab, `Ctrl+Q` quit.
- Planned: NVIDIA driver setup via NVIDIA's official `.run` installer.

## License

MIT

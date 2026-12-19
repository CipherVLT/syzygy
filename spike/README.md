# Syzygy spikes

Two small, measurable experiments for the Rust path. Nothing here ships; it exists to produce
numbers from **your** machine (mangowm, NVIDIA).

| Spike | Crate | Question |
|-------|-------|----------|
| 1 | `dnf-probe` | Can plain Rust list upgrades through `dnf5daemon-server` over D-Bus, unprivileged, and how fast is it compared with the `dnf5` CLI that Syzygy runs today? |
| 2a | `ui-iced` | Sidebar + 300-row package list in **iced** |
| 2b | `ui-gpui` | The same screen in **GPUI** |

`common` is shared: a Rust port of the design-token resolver (`syzygy.design`, byte-for-byte
tested against `tests/golden/tokens_resolved.json`), the fake package list, and the benchmark
recorder. Both UIs read the same `src/syzygy/design/tokens.toml` as the Python app, so
Light/Dark, Solid/Translucent and the compositor/none backdrop behave identically.

## Run

```bash
sudo dnf install rustup gcc pkgconf-pkg-config libxkbcommon-devel libxkbcommon-x11-devel wayland-devel \
  libX11-devel libxcb-devel fontconfig-devel freetype-devel openssl-devel \
  vulkan-loader mesa-vulkan-drivers dnf5daemon-server
rustup default stable && rustup update stable      # GPUI 0.3 needs a very recent Rust (see below)

cd spike
./measure.sh              # everything -> results/<timestamp>/summary.md  (paste it back)
./measure.sh dnf          # Spike 1 only
./measure.sh ui           # Spike 2 only (also samples the installed Qt app as baseline)
./measure.sh manual       # open each UI per backdrop mode for a visual check
SKIP_GPUI=1 ./measure.sh ui          # if one toolkit won't build yet
```

Run it from inside your Wayland session. Close other heavy apps for a fair idle-memory number.

## What it measures

* **idle RSS** – window open for 8 s, nothing happening (Qt app vs iced vs GPUI).
* **auto-scroll** – 15 s sweeping the 300-row list; time to first frame, average/p95/p99/max
  frame interval, frames drawn, RSS and peak RSS. Four configs: dark+translucent with the
  compositor blurring, dark+translucent without, light+translucent, dark+solid.
* **GPUI `--backdrop request`** – asks the compositor for blur via Wayland protocol (GPUI's
  `Blurred` background). On mangowm this is probably unsupported; the run tells us.
* **dnf5daemon** – cold `open_session`, `Rpm.list` for upgrades and installed, versus
  `dnf5 check-upgrade --cacheonly`.

## What it can't measure (look at it)

`./measure.sh manual`, then check: frosted look vs the Python app · double blur with
*Compositor blur* on mangowm · text sharpness at your scale · resize/drag feel · keyboard/IME.

## Notes and known gaps

* **Rust version.** GPUI 0.3.0 uses std APIs (`str::trim_prefix`, `mem::DropGuard`) that were
  still unstable in Rust 1.97, the newest I have here. In my sandbox I could only type-check
  it by force-enabling those features; I could not build, link or run any UI. If `rustup update
  stable` doesn't fix the build, `rustup default nightly` will. iced 0.14 needs Rust 1.88+.
  To compare GPUI forks, replace `gpui`/`gpui_platform` in `ui-gpui/Cargo.toml` with
  `gpui-ce` or `gpui-box` – the code is the same.
* **Not run here:** nothing that needs a display, GPU or system D-Bus. `cargo test` for
  `common` (token parity with Python) passes; everything else is compile-checked only.
* **Frame counts.** iced redraws on demand, so idle frame counts are low by design; the
  benchmark forces a redraw every 16 ms. GPUI requests an animation frame each time.
* **Security.** `dnf5daemon-server` runs as root and most of its D-Bus surface is open to any
  local user; only executing transactions and writing repo config ask polkit (it has had a
  local-root CVE and a session-ownership one, both fixed upstream, 2024 and 2026). This probe
  only reads. Read the result as "is it fast and ergonomic?", not "build the privileged daemon
  on it".

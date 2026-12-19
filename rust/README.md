# Syzygy – Rust workspace

| Crate | What |
|-------|------|
| `core` | Toolkit-neutral logic, ported from the Python `core/` and tested against the same cases: design tokens, compositor-blur detection (mangowm, Hyprland …), progress parsing, and a read-only `dnf5daemon-server` client (`dnf5daemon` feature). |
| `app` | The new UI on **iced**, binary `syzygy-next`. Sidebar for all ten tabs, with the **Updates** tab ported so far; the rest still live in the Python app. |

```bash
sudo dnf install dnf5daemon-server        # data source for the Updates tab
cd rust
cargo run --release -p syzygy-app          # first build takes a few minutes
cargo test                                 # core ports + icon checks
```

Updates → *Update all* (or tick packages → *Update N selected*) runs `pkexec dnf5 -y upgrade …`
and streams the output into the activity panel; listing uses the D-Bus daemon, not the CLI.

Appearance: dark/light via the chip top right (remembered in `~/.config/syzygy-next/scheme`).
Glass is always on; the window is created translucent and `core::desktop_blur` decides whether
the compositor blurs it (mangowm `blur=1`, Hyprland) or whether a near-opaque tint is used.
Overrides: `SYZYGY_SCHEME=light|dark`, `SYZYGY_BACKDROP=compositor|none`.

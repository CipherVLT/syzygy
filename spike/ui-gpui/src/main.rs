//! Spike 2b: the same sidebar + 300-row list in GPUI, driven by tokens.toml.
//!
//! Keys: L scheme · M material · B backdrop · Q quit.   Flags: see ../README.md
//! `--bench SECS` auto-scrolls, then prints one json line and exits.
//!
//! `--backdrop compositor` = plain alpha, the compositor blurs (mangowm/Hyprland rule);
//! `--backdrop request`    = GPUI asks the compositor for blur via Wayland protocol (may be
//!                           unsupported: that is exactly what this flag lets you test).

use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::{
    div, prelude::*, px, size, uniform_list, App, Bounds, Context, FocusHandle, KeyDownEvent,
    Rgba, ScrollStrategy, UniformListScrollHandle, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions,
};
use gpui_platform::application;
use syzygy_spike_common::{bench::Bench, data, parse_color, px as css_px, resolve, Effective};

const ROWS: usize = 300;

fn arg_s(flag: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1).cloned())
}

fn col(tok: &BTreeMap<String, String>, key: &str) -> Rgba {
    let c = parse_color(&tok[key]).unwrap_or_else(|| panic!("colour token {key}"));
    Rgba { r: c.r as f32 / 255.0, g: c.g as f32 / 255.0, b: c.b as f32 / 255.0, a: c.a }
}

struct Spike {
    eff: Effective,
    tok: Rc<BTreeMap<String, String>>,
    pkgs: Rc<Vec<data::Pkg>>,
    selected: usize,
    bench: Bench,
    benching: bool,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl Spike {
    fn retoken(&mut self) {
        self.tok = Rc::new(resolve(&self.eff));
    }

    fn pill(&self, id: &'static str, label: &str, cx: &mut Context<Self>, f: fn(&mut Self)) -> impl IntoElement {
        let t = &self.tok;
        div()
            .id(id)
            .cursor_pointer()
            .px(px(14.0))
            .py(px(5.0))
            .rounded(px(14.0))
            .border_1()
            .border_color(col(t, "border"))
            .bg(col(t, "pill_bg"))
            .text_color(col(t, "subtext"))
            .text_size(px(12.0))
            .hover(|s| s.bg(col(t, "pill_hover")))
            .on_click(cx.listener(move |this, _ev, _w, cx| {
                f(this);
                cx.notify();
            }))
            .child(label.to_string())
    }
}

impl gpui::Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.bench.frame();
        if self.benching {
            if self.bench.done() {
                println!("{}", self.bench.report(&format!(",\"rows\":{ROWS}")));
                cx.quit();
            } else {
                // keep rendering every frame and sweep the list up and down
                window.request_animation_frame();
                let t = self.bench.elapsed();
                let sweep = (t * 14.0) as usize % (2 * ROWS);
                let ix = if sweep < ROWS { sweep } else { 2 * ROWS - 1 - sweep };
                self.scroll.scroll_to_item(ix.min(ROWS - 1), ScrollStrategy::Top);
            }
        }

        let tok = self.tok.clone();
        let radius = css_px(&tok["root_radius"]);
        let pkgs = self.pkgs.clone();
        let selected = self.selected;

        let pills = div()
            .flex()
            .gap_2()
            .child(self.pill("p-scheme", if self.eff.dark() { "Dark" } else { "Light" }, cx, |s| {
                s.eff.scheme = if s.eff.dark() { "light" } else { "dark" }.into();
                s.retoken();
            }))
            .child(self.pill("p-material", if self.eff.translucent() { "Translucent" } else { "Solid" }, cx, |s| {
                // like Qt/iced: the window was created translucent or not; Solid is always possible
                if s.eff.translucent() {
                    s.eff = Effective::new(&s.eff.scheme, "solid", "none");
                    s.retoken();
                }
            }))
            .child(self.pill(
                "p-backdrop",
                if self.eff.backdrop == "compositor" { "Compositor blur" } else { "No blur" },
                cx,
                |s| {
                    if s.eff.translucent() {
                        s.eff.backdrop = if s.eff.backdrop == "compositor" { "none" } else { "compositor" }.into();
                        s.retoken();
                    }
                },
            ));

        let header = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().text_size(px(17.0)).text_color(col(&tok, "accent")).child("Syzygy"))
            .child(div().text_size(px(12.0)).text_color(col(&tok, "muted")).child("spike · gpui"))
            .child(div().flex_1())
            .child(pills);

        let items = ["Updates", "Installed", "Search", "Flatpak", "Maintenance", "Kernels", "Devices", "Tweaks"];
        let mut sidebar = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .p(px(10.0))
            .w(px(190.0))
            .h_full()
            .rounded(px(14.0))
            .border_1()
            .border_color(col(&tok, "border"))
            .bg(col(&tok, "sidebar_bg"));
        for (i, name) in items.iter().enumerate() {
            let on = i == selected;
            let t = tok.clone();
            sidebar = sidebar.child(
                div()
                    .id(("side", i))
                    .cursor_pointer()
                    .px(px(12.0))
                    .py(px(7.0))
                    .rounded(px(14.0))
                    .border_1()
                    .border_color(if on { col(&tok, "accent") } else { col(&tok, "border") })
                    .bg(if on { col(&tok, "accent") } else { col(&tok, "pill_bg") })
                    .text_size(px(13.0))
                    .text_color(if on { col(&tok, "accent_text") } else { col(&tok, "text") })
                    .hover(move |s| if on { s } else { s.bg(col(&t, "pill_hover")) })
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.selected = i;
                        cx.notify();
                    }))
                    .child(name.to_string()),
            );
        }

        let row_tok = tok.clone();
        let list = uniform_list("pkgs", ROWS, move |range, _w, _cx| {
            let t = &row_tok;
            range
                .map(|i| {
                    let p = &pkgs[i];
                    div()
                        .id(("row", i))
                        .h(px(70.0))
                        .mb(px(8.0))
                        .px(px(16.0))
                        .flex()
                        .items_center()
                        .gap_3()
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(col(t, "border"))
                        .bg(col(t, "surface"))
                        .hover(|s| s.border_color(col(t, "accent_border")).bg(col(t, "surface_hover")))
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .items_center()
                                        .child(div().text_size(px(14.0)).text_color(col(t, "text")).child(p.name.clone()))
                                        .child(div().text_size(px(12.0)).text_color(col(t, "subtext")).child(p.version.clone()))
                                        .child(div().text_size(px(11.0)).text_color(col(t, "muted")).child(p.source)),
                                )
                                .child(div().text_size(px(12.0)).text_color(col(t, "subtext")).child(p.summary.clone())),
                        )
                        .child(
                            div()
                                .px(px(16.0))
                                .py(px(6.0))
                                .rounded(px(15.0))
                                .bg(col(t, "accent"))
                                .text_color(col(t, "accent_text"))
                                .text_size(px(12.0))
                                .child(if p.installed { "Remove" } else { "Install" }),
                        )
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .h_full();

        let body = div().flex().flex_1().gap_3().min_h(px(0.0)).child(sidebar).child(list);
        let status = div().text_size(px(11.0)).text_color(col(&tok, "muted")).child(format!(
            "{ROWS} rows · {} · {}/{}",
            self.eff.scheme, self.eff.material, self.eff.backdrop
        ));

        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| {
                match ev.keystroke.key.as_str() {
                    "l" => {
                        this.eff.scheme = if this.eff.dark() { "light" } else { "dark" }.into();
                        this.retoken();
                    }
                    "m" if this.eff.translucent() => {
                        this.eff = Effective::new(&this.eff.scheme, "solid", "none");
                        this.retoken();
                    }
                    "b" if this.eff.translucent() => {
                        this.eff.backdrop = if this.eff.backdrop == "compositor" { "none" } else { "compositor" }.into();
                        this.retoken();
                    }
                    "q" => cx.quit(),
                    _ => return,
                }
                cx.notify();
            }))
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(radius))
            .border_1()
            .border_color(col(&tok, "root_border"))
            .bg(col(&tok, "window_bg"))
            .text_color(col(&tok, "text"))
            .child(header)
            .child(body)
            .child(status)
    }
}

fn main() {
    syzygy_spike_common::bench::mark_start();
    let secs: f64 = arg_s("--bench").and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let backdrop_arg = arg_s("--backdrop").unwrap_or_else(|| "compositor".into());
    let request_blur = backdrop_arg == "request";
    let eff = Effective::new(
        &arg_s("--scheme").unwrap_or_else(|| "dark".into()),
        &arg_s("--material").unwrap_or_else(|| "translucent".into()),
        if request_blur { "compositor" } else { &backdrop_arg },
    );

    application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);
        let background = if !eff.translucent() {
            WindowBackgroundAppearance::Opaque
        } else if request_blur {
            WindowBackgroundAppearance::Blurred
        } else {
            WindowBackgroundAppearance::Transparent
        };
        let eff2 = eff.clone();
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: background,
                app_id: Some("syzygy-spike".into()),
                ..Default::default()
            },
            move |window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                cx.new(|_| Spike {
                    tok: Rc::new(resolve(&eff2)),
                    eff: eff2,
                    pkgs: Rc::new(data::packages(ROWS)),
                    selected: 0,
                    benching: secs > 0.0,
                    bench: Bench::new("gpui", secs),
                    scroll: UniformListScrollHandle::new(),
                    focus,
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

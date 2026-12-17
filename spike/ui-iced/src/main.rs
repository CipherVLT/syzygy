//! Spike 2a: sidebar + 300-row package list in iced, driven by tokens.toml.
//!
//! Keys: L scheme · M material · B backdrop · Q quit.   Flags: see ../README.md
//! `--bench SECS` auto-scrolls, then prints one json line and exits.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use iced::widget::{button, column, container, row, scrollable, text, Space};
use iced::{
    border, keyboard, time, window, Background, Border, Color, Element, Length, Subscription, Task,
    Theme,
};
use syzygy_spike_common::{bench::Bench, data, parse_color, px, resolve, Effective};

const LIST_ID: &str = "pkgs";
const ROWS: usize = 300;
const ROW_H: f32 = 78.0; // approx, only used to drive auto-scroll

fn main() -> iced::Result {
    syzygy_spike_common::bench::mark_start();
    let secs = arg_f64("--bench").unwrap_or(0.0);
    let eff = Effective::new(
        &arg_s("--scheme").unwrap_or_else(|| "dark".into()),
        &arg_s("--material").unwrap_or_else(|| "translucent".into()),
        &arg_s("--backdrop").unwrap_or_else(|| "compositor".into()),
    );
    let translucent = eff.translucent();

    iced::application(
        move || (State::new(eff.clone(), Bench::new("iced", secs)), Task::none()),
        State::update,
        State::view,
    )
    .title("Syzygy spike – iced")
    .window_size((1180.0, 760.0))
    .transparent(translucent) // fixed at creation, same constraint as Qt
    .decorations(true)
    .subscription(State::subscription)
    .theme(State::theme)
    .style(|state: &State, _| iced::theme::Style {
        background_color: if state.eff.translucent() { Color::TRANSPARENT } else { state.col("window_bg") },
        text_color: state.col("text"),
    })
    .run()
}

fn arg_s(flag: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1).cloned())
}
fn arg_f64(flag: &str) -> Option<f64> {
    arg_s(flag).and_then(|s| s.parse().ok())
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
enum Msg {
    ToggleScheme,
    ToggleMaterial,
    ToggleBackdrop,
    Select(usize),
    Key(keyboard::Key),
    Frame(Instant),
    Tick,
}

struct State {
    eff: Effective,
    tok: BTreeMap<String, String>,
    pkgs: Vec<data::Pkg>,
    selected: usize,
    bench: Bench,
    benching: bool,
    scroll_y: f32,
}

impl State {
    fn new(eff: Effective, bench: Bench) -> Self {
        let benching = bench.seconds > 0.0;
        Self { tok: resolve(&eff), eff, pkgs: data::packages(ROWS), selected: 0, bench, benching, scroll_y: 0.0 }
    }

    fn col(&self, key: &str) -> Color {
        let c = parse_color(&self.tok[key]).unwrap_or_else(|| panic!("colour token {key}"));
        Color::from_rgba8(c.r, c.g, c.b, c.a)
    }

    fn retoken(&mut self) {
        self.tok = resolve(&self.eff);
    }

    fn theme(&self) -> Theme {
        Theme::custom(
            "syzygy".to_string(),
            iced::theme::Palette {
                background: self.col("window_bg"),
                text: self.col("text"),
                primary: self.col("accent"),
                success: self.col("success"),
                warning: self.col("warning"),
                danger: self.col("danger"),
            },
        )
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::ToggleScheme => {
                self.eff.scheme = if self.eff.dark() { "light" } else { "dark" }.into();
                self.retoken();
            }
            Msg::ToggleMaterial => {
                // Like Qt: a window created opaque cannot become translucent later.
                if self.eff.translucent() {
                    self.eff = Effective::new(&self.eff.scheme, "solid", "none");
                    self.retoken();
                }
            }
            Msg::ToggleBackdrop => {
                if self.eff.translucent() {
                    self.eff.backdrop = if self.eff.backdrop == "compositor" { "none" } else { "compositor" }.into();
                    self.retoken();
                }
            }
            Msg::Select(i) => self.selected = i,
            Msg::Key(k) => {
                if let keyboard::Key::Character(c) = k {
                    match c.as_str() {
                        "l" => return self.update(Msg::ToggleScheme),
                        "m" => return self.update(Msg::ToggleMaterial),
                        "b" => return self.update(Msg::ToggleBackdrop),
                        "q" => return iced::exit(),
                        _ => {}
                    }
                }
            }
            Msg::Frame(_) => {
                self.bench.frame();
                if self.benching && self.bench.done() {
                    println!("{}", self.bench.report(&format!(",\"rows\":{ROWS}")));
                    return iced::exit();
                }
            }
            Msg::Tick => {
                // auto-scroll back and forth through the list
                let max = ROWS as f32 * ROW_H;
                let t = self.bench.elapsed() as f32;
                self.scroll_y = ((t * 900.0) % (2.0 * max) - max).abs();
                return iced::widget::operation::scroll_to(
                    LIST_ID,
                    scrollable::AbsoluteOffset { x: Some(0.0), y: Some(self.scroll_y) },
                );
            }
        }
        Task::none()
    }

    fn subscription(&self) -> Subscription<Msg> {
        let mut subs = vec![
            window::frames().map(Msg::Frame),
            keyboard::listen().filter_map(|e| match e {
                keyboard::Event::KeyPressed { key, .. } => Some(Msg::Key(key)),
                _ => None,
            }),
        ];
        if self.benching {
            subs.push(time::every(Duration::from_millis(16)).map(|_| Msg::Tick));
        }
        Subscription::batch(subs)
    }

    // ------------------------------------------------------------------ view
    fn view(&self) -> Element<'_, Msg> {
        let radius = px(&self.tok["root_radius"]);
        let (root_bg, root_border) = (self.col("window_bg"), self.col("root_border"));

        let header = row![
            text("Syzygy").size(17).color(self.col("accent")),
            text("spike · iced").size(12).color(self.col("muted")),
            Space::new().width(Length::Fill),
            self.pill(&format!("{}", if self.eff.dark() { "Dark" } else { "Light" }), Msg::ToggleScheme),
            self.pill(if self.eff.translucent() { "Translucent" } else { "Solid" }, Msg::ToggleMaterial),
            self.pill(if self.eff.backdrop == "compositor" { "Compositor blur" } else { "No blur" }, Msg::ToggleBackdrop),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);

        let items = ["Updates", "Installed", "Search", "Flatpak", "Maintenance", "Kernels", "Devices", "Tweaks"];
        let mut side = column![].spacing(6);
        for (i, name) in items.iter().enumerate() {
            side = side.push(self.side_item(name, i == self.selected, Msg::Select(i)));
        }
        let sidebar = container(side).padding(10).width(190).height(Length::Fill).style({
            let (bg, bd) = (self.col("sidebar_bg"), self.col("border"));
            move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: bd, width: 1.0, radius: 14.0.into() },
                ..Default::default()
            }
        });

        let mut list = column![].spacing(8).padding([0, 6]);
        for p in &self.pkgs {
            list = list.push(self.card(p));
        }
        let list = scrollable(list).id(LIST_ID).height(Length::Fill).width(Length::Fill);

        let body = row![sidebar, list].spacing(12).height(Length::Fill);
        let status = text(format!(
            "{} rows · {} · {}/{}",
            ROWS, self.eff.scheme, self.eff.material, self.eff.backdrop
        ))
        .size(11)
        .color(self.col("muted"));

        container(column![header, body, status].spacing(10).padding([10, 14]))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(root_bg)),
                border: Border { color: root_border, width: 1.0, radius: radius.into() },
                ..Default::default()
            })
            .into()
    }

    fn pill<'a>(&self, label: &str, msg: Msg) -> Element<'a, Msg> {
        let (bg, hover, fg, bd) = (self.col("pill_bg"), self.col("pill_hover"), self.col("subtext"), self.col("border"));
        button(text(label.to_string()).size(12))
            .padding([5, 14])
            .on_press(msg)
            .style(move |_, status| {
                let bg = if matches!(status, button::Status::Hovered | button::Status::Pressed) { hover } else { bg };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: fg,
                    border: Border { color: bd, width: 1.0, radius: border::radius(14) },
                    ..Default::default()
                }
            })
            .into()
    }

    fn side_item<'a>(&self, label: &str, selected: bool, msg: Msg) -> Element<'a, Msg> {
        let (accent, accent_text, pill, hover, text_c, bd) = (
            self.col("accent"), self.col("accent_text"), self.col("pill_bg"),
            self.col("pill_hover"), self.col("text"), self.col("border"),
        );
        button(text(label.to_string()).size(13))
            .width(Length::Fill)
            .padding([7, 12])
            .on_press(msg)
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(Background::Color(if selected { accent } else if hovered { hover } else { pill })),
                    text_color: if selected { accent_text } else { text_c },
                    border: Border { color: if selected { accent } else { bd }, width: 1.0, radius: border::radius(14) },
                    ..Default::default()
                }
            })
            .into()
    }

    fn card<'a>(&self, p: &'a data::Pkg) -> Element<'a, Msg> {
        let (surface, bd, name_c, sub_c, accent, accent_text, muted) = (
            self.col("surface"), self.col("border"), self.col("text"), self.col("subtext"),
            self.col("accent"), self.col("accent_text"), self.col("muted"),
        );
        let info = column![
            row![
                text(&p.name).size(14).color(name_c),
                text(&p.version).size(12).font(iced::Font::MONOSPACE).color(sub_c),
                text(p.source).size(11).color(muted),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center),
            text(&p.summary).size(12).color(sub_c),
        ]
        .spacing(3)
        .width(Length::Fill);

        let label = if p.installed { "Remove" } else { "Install" };
        let action = button(text(label).size(12)).padding([6, 16]).style(move |_, _| button::Style {
            background: Some(Background::Color(accent)),
            text_color: accent_text,
            border: Border { radius: border::radius(15), ..Default::default() },
            ..Default::default()
        });

        container(row![info, action].spacing(12).align_y(iced::Alignment::Center))
            .padding([12, 16])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(surface)),
                border: Border { color: bd, width: 1.0, radius: 12.0.into() },
                ..Default::default()
            })
            .into()
    }
}

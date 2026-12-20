//! Shared widgets: header, sidebar, chips, segmented controls, inputs, package rows.

use iced::widget::{button, column, container, row, text, text_input, tooltip};
use iced::{border, Background, Border, Element, Length};
use syzygy_core::models::{Package, Source};

use crate::icons::{icon, Icon};
use crate::{spacer, Action, Msg, State, TABS};

/// Shorten to `max` characters with an ellipsis (rows never overflow into the next column).
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max.saturating_sub(1)).collect::<String>().trim_end()) }
}

/// Windows narrower than this (tiled, half-screen, second monitor) use the short name cap.
const COMPACT_BELOW: f32 = 1300.0;
/// Names in compact windows show this many letters, then "…".
pub const COMPACT_NAME_LETTERS: usize = 17;

/// First `n` characters, then "…" if anything was cut.
pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>().trim_end()) }
}

/// Width of the list area: window minus sidebar, gaps and scrollbar.
const CHROME_W: f32 = 184.0 + 12.0 + 28.0 + 16.0;
const MONO_CHAR: f32 = 7.3; // 12 px monospace
const UI_CHAR: f32 = 7.4; // 13 px proportional, average

impl State {
    pub fn compact(&self) -> bool { self.win_w < COMPACT_BELOW }

    /// Name text for a row: 17 letters + "…" in compact windows, otherwise as many as fit.
    pub fn name_text(&self, name: &str, fit: usize) -> String {
        if self.compact() { truncate(name, COMPACT_NAME_LETTERS.min(fit)) } else { ellipsize(name, fit) }
    }

    pub fn list_width(&self) -> f32 { (self.win_w - CHROME_W).max(300.0) }

    /// Below this the size/repo column is dropped so names keep room.
    pub fn show_extra_col(&self) -> bool { self.list_width() >= 720.0 }

    /// How many characters the name may use after the fixed columns are taken out.
    pub fn name_chars(&self, badge_px: f32, action_px: f32) -> usize {
        let version = 150.0;
        let extra = if self.show_extra_col() { 150.0 + 12.0 } else { 0.0 };
        let fixed = version + 70.0 + action_px + extra + 12.0 * 3.0 + 24.0 + badge_px;
        (((self.list_width() - fixed) / UI_CHAR).floor() as usize).clamp(8, 60)
    }

    pub fn header(&self) -> Element<'_, Msg> {
        let title = TABS.iter().find(|t| t.0 == self.tab).map_or("", |t| t.1);
        let glyph = if self.eff.dark() { Icon::Moon } else { Icon::Sun };
        row![
            text("Syzygy").size(18).color(self.col("accent")),
            text(title).size(13).color(self.col("muted")),
            spacer(),
            self.chip(glyph, if self.eff.dark() { "Dark" } else { "Light" }, Msg::ToggleScheme),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .into()
    }

    pub fn chip<'a>(&self, glyph: Icon, label: &str, msg: Msg) -> Element<'a, Msg> {
        let (bg, hover, fg, bd) = (self.col("pill_bg"), self.col("pill_hover"), self.col("subtext"), self.col("border"));
        button(row![icon(glyph, 14.0, fg), text(label.to_string()).size(12)].spacing(6).align_y(iced::Alignment::Center))
            .padding([5, 12])
            .on_press(msg)
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if matches!(st, button::Status::Hovered | button::Status::Pressed) { hover } else { bg })),
                text_color: fg,
                border: Border { color: bd, width: 1.0, radius: border::radius(14) },
                ..Default::default()
            })
            .into()
    }

    pub fn sidebar(&self) -> Element<'_, Msg> {
        let mut col = column![].spacing(4);
        for (tab, label, glyph) in TABS {
            let on = tab == self.tab;
            let (accent, accent_text, hover, text_c) =
                (self.col("accent"), self.col("accent_text"), self.col("pill_hover"), self.col("text"));
            let fg = if on { accent_text } else { text_c };
            col = col.push(
                button(row![icon(glyph, 16.0, fg), text(label).size(13)].spacing(10).align_y(iced::Alignment::Center))
                    .width(Length::Fill)
                    .padding([7, 12])
                    .on_press(Msg::Select(tab))
                    .style(move |_, st| button::Style {
                        background: if on {
                            Some(Background::Color(accent))
                        } else if matches!(st, button::Status::Hovered | button::Status::Pressed) {
                            Some(Background::Color(hover))
                        } else {
                            None
                        },
                        text_color: fg,
                        border: Border { radius: border::radius(10), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        let (bg, bd) = (self.col("sidebar_bg"), self.col("border"));
        container(col)
            .padding(8)
            .width(184)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(bg)),
                border: Border { color: bd, width: 1.0, radius: 14.0.into() },
                ..Default::default()
            })
            .into()
    }

    pub fn primary<'a>(&self, label: &str, msg: Option<Msg>) -> Element<'a, Msg> {
        self.solid(label, msg, self.col("accent"), self.col("accent_hover"))
    }

    pub fn danger_button<'a>(&self, label: &str, msg: Option<Msg>) -> Element<'a, Msg> {
        let d = self.col("danger");
        self.solid(label, msg, d, d)
    }

    fn solid<'a>(&self, label: &str, msg: Option<Msg>, base: iced::Color, hover_c: iced::Color) -> Element<'a, Msg> {
        let (fg, dim) = (self.col("accent_text"), self.col("border_strong"));
        button(text(label.to_string()).size(12))
            .padding([6, 16])
            .on_press_maybe(msg)
            .style(move |_, st| {
                let bg = match st {
                    button::Status::Disabled => dim,
                    button::Status::Hovered | button::Status::Pressed => hover_c,
                    _ => base,
                };
                button::Style { background: Some(Background::Color(bg)), text_color: fg, border: Border { radius: border::radius(14), ..Default::default() }, ..Default::default() }
            })
            .into()
    }

    /// Small outlined button used in dense rows.
    pub fn ghost<'a>(&self, label: &str, msg: Option<Msg>, tint: iced::Color) -> Element<'a, Msg> {
        let (hover, dim) = (self.col("pill_hover"), self.col("muted"));
        button(text(label.to_string()).size(12))
            .padding([4, 12])
            .on_press_maybe(msg)
            .style(move |_, st| {
                let off = matches!(st, button::Status::Disabled);
                button::Style {
                    background: matches!(st, button::Status::Hovered | button::Status::Pressed).then_some(Background::Color(hover)),
                    text_color: if off { dim } else { tint },
                    border: Border { color: if off { dim } else { tint }, width: 1.0, radius: border::radius(12) },
                    ..Default::default()
                }
            })
            .into()
    }

    /// Segmented control: one button per option, the selected one filled.
    pub fn segmented<'a, T: Copy + PartialEq + 'a>(&self, options: &[(T, &str)], current: T, msg: impl Fn(T) -> Msg + 'a) -> Element<'a, Msg> {
        let (accent, accent_text, hover, fg, bd) = (self.col("accent"), self.col("accent_text"), self.col("pill_hover"), self.col("subtext"), self.col("border"));
        let mut r = row![].spacing(2);
        for (value, label) in options {
            let on = *value == current;
            r = r.push(
                button(text(label.to_string()).size(12))
                    .padding([4, 12])
                    .on_press(msg(*value))
                    .style(move |_, st| button::Style {
                        background: if on { Some(Background::Color(accent)) } else if matches!(st, button::Status::Hovered) { Some(Background::Color(hover)) } else { None },
                        text_color: if on { accent_text } else { fg },
                        border: Border { radius: border::radius(10), ..Default::default() },
                        ..Default::default()
                    }),
            );
        }
        container(r).padding(2).style(move |_| container::Style {
            border: Border { color: bd, width: 1.0, radius: border::radius(12) },
            ..Default::default()
        }).into()
    }

    pub fn input<'a>(&self, placeholder: &str, value: &str, on_input: impl Fn(String) -> Msg + 'a) -> text_input::TextInput<'a, Msg> {
        let (bg, bd, v, ph, sel) = (self.col("input_bg"), self.col("border"), self.col("text"), self.col("muted"), self.col("selection"));
        text_input(placeholder, value)
            .on_input(on_input)
            .padding([6, 12])
            .size(13)
            .style(move |_, _| text_input::Style {
                background: Background::Color(bg),
                border: Border { color: bd, width: 1.0, radius: border::radius(12) },
                icon: ph, placeholder: ph, value: v, selection: sel,
            })
    }

    pub fn card<'a>(&self, content: impl Into<Element<'a, Msg>>) -> container::Container<'a, Msg> {
        let (surface, bd) = (self.col("surface"), self.col("border"));
        container(content).padding([8, 12]).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border { color: bd, width: 1.0, radius: 10.0.into() },
            ..Default::default()
        })
    }

    /// Dense row container with hover and selected states (selection = last clicked row).
    pub fn row_card<'a>(&self, content: impl Into<Element<'a, Msg>>, key: String) -> Element<'a, Msg> {
        let (surface, hover, bd, accent) = (self.col("surface"), self.col("surface_hover"), self.col("border"), self.col("accent"));
        let selected = self.row.as_deref() == Some(key.as_str());
        button(content.into())
            .padding([8, 12])
            .width(Length::Fill)
            .on_press(Msg::SelectRow(key))
            .style(move |_, st| button::Style {
                background: Some(Background::Color(if selected || matches!(st, button::Status::Hovered | button::Status::Pressed) { hover } else { surface })),
                text_color: iced::Color::WHITE,
                border: Border { color: if selected { accent } else { bd }, width: if selected { 1.5 } else { 1.0 }, radius: 10.0.into() },
                ..Default::default()
            })
            .into()
    }

    pub fn badge<'a>(&self, label: &str, tint: iced::Color) -> Element<'a, Msg> {
        container(text(label.to_string()).size(10).color(tint)).padding([1, 7]).style(move |_| container::Style {
            border: Border { color: tint, width: 1.0, radius: border::radius(8) },
            ..Default::default()
        }).into()
    }

    pub fn tip<'a>(&self, content: impl Into<Element<'a, Msg>>, body: &str) -> Element<'a, Msg> {
        if body.is_empty() { return content.into(); }
        let (bg, bd, fg) = (self.col("tooltip_bg"), self.col("border_strong"), self.col("text"));
        let tip = container(text(body.to_string()).size(12).color(fg)).padding([6, 10]).max_width(420).style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border { color: bd, width: 1.0, radius: 8.0.into() },
            ..Default::default()
        });
        tooltip(content.into(), tip, tooltip::Position::Bottom).into()
    }

    /// One dense line per package. `lock` disables removal and explains why.
    pub fn package_row<'a>(&self, p: &'a Package, lock: Option<String>, installable: bool) -> Element<'a, Msg> {
        let (name_c, sub_c, muted) = (self.col("text"), self.col("subtext"), self.col("muted"));
        let src_tint = match p.source { Source::Flatpak => self.col("accent"), Source::Copr => self.col("warning"), Source::Terra => self.col("success"), Source::Dnf => self.col("muted") };
        let idle = !self.running();
        let key = p.key();
        let has_lock = lock.is_some();
        let action: Element<'a, Msg> = if p.installed {
            if has_lock {
                self.ghost("Locked", None, muted)
            } else if self.confirm.as_deref() == Some(key.as_str()) {
                row![
                    self.danger_button("Confirm remove", idle.then(|| Msg::Act(p.clone(), Action::Remove))),
                    self.ghost("Cancel", Some(Msg::CancelConfirm), sub_c),
                ].spacing(6).into()
            } else {
                self.ghost("Remove", idle.then(|| Msg::Act(p.clone(), Action::Remove)), self.col("danger"))
            }
        } else if installable {
            self.primary("Install", idle.then(|| Msg::Act(p.clone(), Action::Install)))
        } else {
            text("").into()
        };

        let confirming = self.confirm.as_deref() == Some(key.as_str());
        let action_px = if confirming { 200.0 } else { 100.0 };
        let badge_px = if p.installed && installable { 72.0 } else { 0.0 };
        let name_max = self.name_chars(badge_px, action_px);
        let mut name = row![text(self.name_text(&p.name, name_max)).size(13).color(name_c).wrapping(iced::widget::text::Wrapping::None)].spacing(8).align_y(iced::Alignment::Center);
        if p.installed && installable { name = name.push(self.badge("installed", self.col("success"))); }
        let version_max = (150.0 / MONO_CHAR) as usize;
        let mut line = row![
            container(name).width(Length::Fill).clip(true),
            container(text(ellipsize(&p.version, version_max)).size(12).font(iced::Font::MONOSPACE).color(sub_c).wrapping(iced::widget::text::Wrapping::None)).width(150).clip(true),
            container(self.badge(p.source.label(), src_tint)).width(70),
        ];
        if self.show_extra_col() {
            line = line.push(container(text(p.size.clone().unwrap_or_else(|| p.repo.clone())).size(11).color(muted).wrapping(iced::widget::text::Wrapping::None)).width(150).clip(true));
        }
        let line = line
            .push(container(action).width(action_px).align_x(iced::alignment::Horizontal::Right))
            .spacing(12)
            .align_y(iced::Alignment::Center);

        let shortened = p.name.chars().count() > if self.compact() { COMPACT_NAME_LETTERS } else { name_max } || p.version.chars().count() > version_max;
        let body = lock.unwrap_or_else(|| if shortened { format!("{} {}\n{}", p.name, p.version, p.summary).trim().to_string() } else { p.summary.clone() });
        self.tip(self.row_card(line, key), &body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_caps_at_n_letters_then_ellipsis() {
        assert_eq!(truncate("The Honkers Railway Launcher", 17), "The Honkers Railw…");
        assert_eq!(truncate("ProtonPlus", 17), "ProtonPlus");
        assert_eq!(truncate("exactly seventeen", 17), "exactly seventeen");
        assert_eq!(truncate("exactly seventeen!", 17), "exactly seventeen…");
    }
}

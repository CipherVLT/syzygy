//! Icon set: simple 24×24 stroke icons, drawn for Syzygy. They are tinted at draw time, so one
//! file works for Light, Dark and every accent colour.

use iced::widget::{svg, Svg};
use iced::{Color, Length};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Search, Installed, Updates, Flatpak, Maintenance, Repos, Kernels, Devices, Fpm, Tweaks,
    Refresh, Check, Close, Sun, Moon, Terminal,
}

fn body(icon: Icon) -> &'static str {
    match icon {
        Icon::Search => r#"<circle fill="black" fill-opacity=".18" cx="11" cy="11" r="6.5"/><path d="M16 16l4.5 4.5"/>"#,
        Icon::Installed => r#"<path fill="black" fill-opacity=".18" d="M12 3l8 4.5v9L12 21l-8-4.5v-9z"/><path d="M4 7.5l8 4.5 8-4.5M12 12v9"/>"#,
        Icon::Updates => r#"<path d="M12 4v10M7.5 10l4.5 4.5 4.5-4.5"/><path fill="black" fill-opacity=".18" d="M5 17h14v3H5z"/>"#,
        Icon::Flatpak => r#"<path fill="black" fill-opacity=".18" d="M12 4l8 4-8 4-8-4z"/><path d="M4 12l8 4 8-4M4 16l8 4 8-4"/>"#,
        Icon::Maintenance => r#"<circle fill="black" fill-opacity=".18" cx="12" cy="12" r="3.4"/><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M18.4 5.6l-2.1 2.1M7.7 16.3l-2.1 2.1"/>"#,
        Icon::Repos => r#"<ellipse fill="black" fill-opacity=".18" cx="12" cy="6" rx="7" ry="3"/><path d="M5 6v6c0 1.7 3.1 3 7 3s7-1.3 7-3V6M5 12v6c0 1.7 3.1 3 7 3s7-1.3 7-3v-6"/>"#,
        Icon::Kernels => r#"<rect fill="black" fill-opacity=".18" x="6" y="6" width="12" height="12" rx="2"/><rect x="9.5" y="9.5" width="5" height="5" rx="1"/><path d="M9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/>"#,
        Icon::Devices => r#"<rect fill="black" fill-opacity=".18" x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>"#,
        Icon::Fpm => r#"<path d="M4 20l9-9"/><path fill="black" fill-opacity=".18" d="M13 4l7 7-3 3-7-7z"/>"#,
        Icon::Tweaks => r#"<path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle fill="black" fill-opacity=".18" cx="16" cy="7" r="2.2"/><circle fill="black" fill-opacity=".18" cx="8" cy="17" r="2.2"/>"#,
        Icon::Refresh => r#"<path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 4v7h-7"/>"#,
        Icon::Check => r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#,
        Icon::Close => r#"<path d="M6 6l12 12M18 6L6 18"/>"#,
        Icon::Sun => r#"<circle fill="black" fill-opacity=".18" cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M18.4 5.6L17 7M7 17l-1.4 1.4"/>"#,
        Icon::Moon => r#"<path fill="black" fill-opacity=".18" d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/>"#,
        Icon::Terminal => r#"<path d="M5 7l5 5-5 5M12 18h7"/>"#,
    }
}

fn markup(icon: Icon) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"##,
        body(icon)
    )
}

pub fn icon<'a>(icon: Icon, size: f32, color: Color) -> Svg<'a> {
    svg(svg::Handle::from_memory(markup(icon).into_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| svg::Style { color: Some(color) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_well_formed_xml() {
        use Icon::*;
        for i in [Search, Installed, Updates, Flatpak, Maintenance, Repos, Kernels, Devices, Fpm, Tweaks,
                  Refresh, Check, Close, Sun, Moon, Terminal] {
            let m = markup(i);
            assert_eq!(m.matches('<').count(), m.matches('>').count(), "{i:?}");
            assert!(m.starts_with("<svg") && m.ends_with("</svg>"), "{i:?}");
        }
    }
}

//! Shared by the spikes: the design-token resolver (a Rust port of `syzygy.design`), a
//! deterministic fake package list, and the benchmark recorder that every UI spike reports with.
//!
//! The resolver must produce byte-identical strings to the Python one; `tests/golden` pins that.

use serde::Deserialize;
use std::collections::BTreeMap;

pub mod bench;
pub mod data;

const TOKENS_TOML: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../src/syzygy/design/tokens.toml"
));

#[derive(Deserialize)]
struct Tokens {
    schema: u32,
    backdrop: BTreeMap<String, BTreeMap<String, f64>>,
    scheme: BTreeMap<String, SchemeDef>,
}

#[derive(Deserialize)]
struct SchemeDef {
    dark: bool,
    tokens: BTreeMap<String, Token>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Alpha {
    Window(#[allow(dead_code)] String),
    Num(f64),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Token {
    Plain(String),
    Material { solid: String, glass: String, a: Option<Alpha> },
}

/// What the user picked (`system|light|dark`, `solid|translucent`, `auto|compositor|none`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub scheme: String,
    pub material: String,
    pub backdrop: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { scheme: "system".into(), material: "translucent".into(), backdrop: "auto".into() }
    }
}

/// Concrete values after steps 1–2 of the algorithm in tokens.toml.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effective {
    pub scheme: String,   // light | dark
    pub material: String, // solid | translucent
    pub backdrop: String, // compositor | none
}

impl Effective {
    pub fn new(scheme: &str, material: &str, backdrop: &str) -> Self {
        Self { scheme: scheme.into(), material: material.into(), backdrop: backdrop.into() }
    }
    pub fn dark(&self) -> bool {
        self.scheme == "dark"
    }
    pub fn translucent(&self) -> bool {
        self.material == "translucent"
    }
}

pub fn effective(
    a: &Appearance,
    system_dark: Option<bool>,
    compositor_blur: Option<bool>,
    window_can_be_translucent: bool,
) -> Effective {
    let scheme = match a.scheme.as_str() {
        "light" => "light",
        "dark" => "dark",
        _ => {
            if system_dark == Some(false) {
                "light"
            } else {
                "dark"
            }
        }
    };
    let material = if window_can_be_translucent && a.material != "solid" { "translucent" } else { "solid" };
    if material == "solid" {
        return Effective::new(scheme, "solid", "none");
    }
    let backdrop = match a.backdrop.as_str() {
        "compositor" => "compositor",
        "none" => "none",
        _ => {
            if compositor_blur == Some(true) {
                "compositor"
            } else {
                "none"
            }
        }
    };
    Effective::new(scheme, "translucent", backdrop)
}

fn tokens() -> Tokens {
    let t: Tokens = toml::from_str(TOKENS_TOML).expect("tokens.toml parses");
    assert_eq!(t.schema, 1, "unsupported tokens.toml schema");
    t
}

pub fn window_alpha(e: &Effective) -> f64 {
    tokens().backdrop[&e.backdrop][&e.scheme]
}

fn rgba(hex: &str, alpha: f64) -> String {
    let h = hex.trim_start_matches('#');
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).expect("hex colour");
    format!("rgba({}, {}, {}, {})", c(0), c(2), c(4), alpha)
}

/// All tokens as CSS strings – same output as `syzygy.design.resolve`.
pub fn resolve(e: &Effective) -> BTreeMap<String, String> {
    let t = tokens();
    let alpha_window = t.backdrop.get(&e.backdrop).and_then(|m| m.get(&e.scheme)).copied();
    let mut out = BTreeMap::new();
    for (name, tok) in &t.scheme[&e.scheme].tokens {
        let v = match tok {
            Token::Plain(s) => s.clone(),
            Token::Material { solid, .. } if !e.translucent() => solid.clone(),
            Token::Material { glass, a: None, .. } => glass.clone(),
            Token::Material { glass, a: Some(Alpha::Num(a)), .. } => rgba(glass, *a),
            Token::Material { glass, a: Some(Alpha::Window(_)), .. } => {
                rgba(glass, alpha_window.expect("window alpha for translucent material"))
            }
        };
        out.insert(name.clone(), v);
    }
    out
}

pub fn scheme_is_dark(scheme: &str) -> bool {
    tokens().scheme[scheme].dark
}

/// Parsed colour: 0–255 channels, alpha 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

/// `#rrggbb` or `rgba(r, g, b, a)` (the only forms tokens.toml uses for colours).
pub fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        if h.len() != 6 {
            return None;
        }
        let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        return Some(Color { r: c(0)?, g: c(2)?, b: c(4)?, a: 1.0 });
    }
    let inner = s.strip_prefix("rgba(")?.strip_suffix(')')?;
    let p: Vec<&str> = inner.split(',').map(str::trim).collect();
    if p.len() != 4 {
        return None;
    }
    Some(Color { r: p[0].parse().ok()?, g: p[1].parse().ok()?, b: p[2].parse().ok()?, a: p[3].parse().ok()? })
}

pub fn px(s: &str) -> f32 {
    s.trim_end_matches("px").parse().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_python_golden() {
        let golden: BTreeMap<String, BTreeMap<String, String>> = serde_json::from_str(include_str!(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/golden/tokens_resolved.json")
        ))
        .expect("golden json");
        assert_eq!(golden.len(), 6);
        for (key, expected) in golden {
            let p: Vec<&str> = key.split('/').collect();
            let got = resolve(&Effective::new(p[0], p[1], p[2]));
            assert_eq!(got, expected, "mismatch for {key}");
        }
    }

    #[test]
    fn effective_rules() {
        let mut a = Appearance::default();
        assert_eq!(effective(&a, Some(false), Some(true), true), Effective::new("light", "translucent", "compositor"));
        assert_eq!(effective(&a, None, None, true), Effective::new("dark", "translucent", "none"));
        a.material = "solid".into();
        assert_eq!(effective(&a, None, Some(true), true), Effective::new("dark", "solid", "none"));
        a.material = "translucent".into();
        assert_eq!(effective(&a, None, Some(true), false).material, "solid");
        a.backdrop = "compositor".into();
        assert_eq!(effective(&a, None, Some(false), true).backdrop, "compositor");
    }

    #[test]
    fn colours_parse() {
        assert_eq!(parse_color("#1e1e2e"), Some(Color { r: 30, g: 30, b: 46, a: 1.0 }));
        assert_eq!(parse_color("rgba(17, 17, 27, 0.8)").unwrap().a, 0.8);
        assert_eq!(px("14px"), 14.0);
    }
}

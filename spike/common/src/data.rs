//! Deterministic fake package list so every spike renders identical rows.

#[derive(Clone, Debug)]
pub struct Pkg {
    pub name: String,
    pub version: String,
    pub summary: String,
    pub source: &'static str,
    pub installed: bool,
}

const WORDS: [&str; 16] = [
    "kernel", "gtk", "qt", "mesa", "vulkan", "pipewire", "systemd", "firefox", "gnome", "kde",
    "python", "rust", "llvm", "cairo", "pango", "libinput",
];
const KINDS: [&str; 8] = ["core", "devel", "libs", "tools", "doc", "data", "plugins", "utils"];

pub fn packages(count: usize) -> Vec<Pkg> {
    (0..count)
        .map(|i| {
            let w = WORDS[i % WORDS.len()];
            let k = KINDS[(i / WORDS.len()) % KINDS.len()];
            Pkg {
                name: format!("{w}-{k}-{i:03}"),
                version: format!("{}.{}.{}-{}.fc45", 1 + i % 9, i % 17, i % 5, 1 + i % 3),
                summary: format!("The {w} {k} package – synthetic row {i} used to measure list scrolling and text rendering."),
                source: if i % 7 == 0 { "Flatpak" } else if i % 5 == 0 { "COPR" } else { "Fedora" },
                installed: i % 3 == 0,
            }
        })
        .collect()
}

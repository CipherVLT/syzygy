//! Package model shared by Search, Installed and Updates (port of `syzygy.core.models`).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source { Dnf, Copr, Terra, Flatpak }

impl Source {
    pub fn label(self) -> &'static str {
        match self { Source::Dnf => "RPM", Source::Copr => "COPR", Source::Terra => "Terra", Source::Flatpak => "Flatpak" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub summary: String,
    pub source: Source,
    pub installed: bool,
    pub repo: String,
    pub size: Option<String>,
    pub arch: String,
    pub app_id: Option<String>,
    pub branch: Option<String>,
    /// Flatpak installation ("system"/"user"); empty for RPMs.
    pub installation: String,
}

impl Package {
    pub fn new(name: &str, version: &str, source: Source) -> Self {
        Self {
            name: name.into(), version: version.into(), summary: String::new(), source,
            installed: false, repo: String::new(), size: None, arch: String::new(),
            app_id: None, branch: None, installation: String::new(),
        }
    }

    /// Stable identity for UI state (busy / pending-confirm) and de-duplication.
    pub fn key(&self) -> String {
        match self.source {
            Source::Flatpak => format!("flatpak:{}//{}@{}", self.app_id.as_deref().unwrap_or(&self.name),
                                       self.branch.as_deref().unwrap_or(""), self.installation),
            _ => format!("rpm:{}-{}.{}", self.name, self.version, self.arch),
        }
    }
}

//! Read-only client for `dnf5daemon-server` (system bus, no polkit prompt for these calls).
//!
//! Blocking on purpose: call it from a worker thread (`spawn_blocking`), never the UI thread.
//! Writing calls (install/upgrade) stay with the polkit-gated runner for now – see README.

use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const BUS: &str = "org.rpm.dnf.v0";
const MANAGER_PATH: &str = "/org/rpm/dnf/v0";
const MANAGER: &str = "org.rpm.dnf.v0.SessionManager";
const RPM: &str = "org.rpm.dnf.v0.rpm.Rpm";

type Opts<'a> = HashMap<&'a str, Value<'a>>;
type PkgMap = HashMap<String, OwnedValue>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upgrade {
    pub name: String,
    pub arch: String,
    pub new_evr: String,
    pub old_evr: Option<String>,
    pub repo: String,
    pub download_size: u64,
    pub summary: String,
}

fn s(p: &PkgMap, k: &str) -> String {
    p.get(k).and_then(|v| v.downcast_ref::<&str>().ok().map(str::to_owned)).unwrap_or_default()
}

fn u(p: &PkgMap, k: &str) -> u64 {
    p.get(k).and_then(|v| v.downcast_ref::<u64>().ok()).unwrap_or(0)
}

fn list(rpm: &Proxy, scope: &str, attrs: &[&str], latest: bool) -> Result<Vec<PkgMap>, String> {
    let mut o: Opts = HashMap::new();
    o.insert("package_attrs", Value::from(attrs.to_vec()));
    o.insert("scope", Value::from(scope));
    if latest {
        o.insert("latest-limit", Value::from(1i32));
    }
    rpm.call("list", &(o,)).map_err(|e| format!("Rpm.list({scope}): {e}"))
}

/// Pending upgrades, with the installed version next to each when it can be found.
pub fn list_upgrades() -> Result<Vec<Upgrade>, String> {
    let conn = Connection::system().map_err(|e| format!("system bus: {e}"))?;
    let manager = Proxy::new(&conn, BUS, MANAGER_PATH, MANAGER).map_err(|e| e.to_string())?;
    let opts: Opts = HashMap::new();
    let session: OwnedObjectPath = manager
        .call("open_session", &(opts,))
        .map_err(|e| format!("{e} – is dnf5daemon-server installed?"))?;
    let result = (|| {
        let rpm = Proxy::new(&conn, BUS, session.as_ref(), RPM).map_err(|e| e.to_string())?;
        let ups = list(&rpm, "upgrades", &["name", "arch", "evr", "repo_id", "download_size", "summary"], true)?;
        if ups.is_empty() {
            return Ok(vec![]);
        }
        let installed: HashMap<String, String> = list(&rpm, "installed", &["name", "evr"], false)?
            .iter()
            .map(|p| (s(p, "name"), s(p, "evr")))
            .collect();
        let mut out: Vec<Upgrade> = ups
            .iter()
            .map(|p| Upgrade {
                name: s(p, "name"),
                arch: s(p, "arch"),
                new_evr: s(p, "evr"),
                old_evr: installed.get(&s(p, "name")).cloned(),
                repo: s(p, "repo_id"),
                download_size: u(p, "download_size"),
                summary: s(p, "summary"),
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    })();
    let _: Result<bool, _> = manager.call("close_session", &(session.as_ref(),));
    result
}

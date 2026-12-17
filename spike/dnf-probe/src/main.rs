//! Spike 1: can a small Rust program list upgrades through dnf5daemon-server, unprivileged?
//!
//! Usage: dnf-probe [--installed] [--repeat N]
//! Prints a human summary on stderr and ONE json line on stdout (measure.sh collects it).
//!
//! Needs: `sudo dnf install dnf5daemon-server` (the system bus activates it on first call).

use std::collections::HashMap;
use std::time::Instant;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const BUS: &str = "org.rpm.dnf.v0";
const MANAGER_PATH: &str = "/org/rpm/dnf/v0";
const MANAGER: &str = "org.rpm.dnf.v0.SessionManager";
const RPM: &str = "org.rpm.dnf.v0.rpm.Rpm";

type Opts<'a> = HashMap<&'a str, Value<'a>>;
type PkgMap = HashMap<String, OwnedValue>;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn str_attr(p: &PkgMap, key: &str) -> String {
    p.get(key)
        .and_then(|v| v.downcast_ref::<&str>().ok().map(str::to_owned))
        .unwrap_or_default()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let installed = args.iter().any(|a| a == "--installed");
    let repeat: usize = args
        .iter()
        .position(|a| a == "--repeat")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(1);
    let scope = if installed { "installed" } else { "upgrades" };

    let t_total = Instant::now();
    let conn = match Connection::system() {
        Ok(c) => c,
        Err(e) => return fail("connect", &format!("system bus: {e}")),
    };

    let manager = Proxy::new(&conn, BUS, MANAGER_PATH, MANAGER).expect("proxy");
    let mut open_ms = Vec::new();
    let mut list_ms = Vec::new();
    let mut close_ms = Vec::new();
    let mut count = 0usize;
    let mut sample = Vec::new();
    let mut cold_open_ms = 0.0;

    for round in 0..repeat {
        let t = Instant::now();
        let opts: Opts = HashMap::new();
        let session: OwnedObjectPath = match manager.call("open_session", &(opts,)) {
            Ok(s) => s,
            Err(e) => return fail("open_session", &format!("{e} – is dnf5daemon-server installed?")),
        };
        let open = ms(t);
        if round == 0 {
            cold_open_ms = open;
        }
        open_ms.push(open);

        let rpm = Proxy::new(&conn, BUS, session.as_ref(), RPM).expect("rpm proxy");
        let t = Instant::now();
        let mut o: Opts = HashMap::new();
        o.insert("package_attrs", Value::from(vec!["nevra", "repo_id"]));
        o.insert("scope", Value::from(scope));
        if !installed {
            o.insert("latest-limit", Value::from(1i32));
        }
        let pkgs: Vec<PkgMap> = match rpm.call("list", &(o,)) {
            Ok(p) => p,
            Err(e) => return fail("Rpm.list", &e.to_string()),
        };
        list_ms.push(ms(t));
        count = pkgs.len();
        if round == 0 {
            sample = pkgs
                .iter()
                .take(5)
                .map(|p| format!("{} [{}]", str_attr(p, "nevra"), str_attr(p, "repo_id")))
                .collect();
        }

        let t = Instant::now();
        let _: Result<bool, _> = manager.call("close_session", &(session.as_ref(),));
        close_ms.push(ms(t));
    }

    let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    eprintln!("scope={scope} packages={count}");
    for s in &sample {
        eprintln!("  {s}");
    }
    eprintln!(
        "cold open_session {cold_open_ms:.0} ms | avg open {:.0} ms, list {:.0} ms, close {:.0} ms (x{repeat})",
        avg(&open_ms),
        avg(&list_ms),
        avg(&close_ms)
    );
    println!(
        "{{\"probe\":\"dnf5daemon\",\"scope\":\"{scope}\",\"packages\":{count},\"cold_open_ms\":{cold_open_ms:.0},\"avg_open_ms\":{:.0},\"avg_list_ms\":{:.0},\"avg_close_ms\":{:.0},\"total_ms\":{:.0},\"unprivileged\":true}}",
        avg(&open_ms),
        avg(&list_ms),
        avg(&close_ms),
        ms(t_total)
    );
}

fn fail(stage: &str, why: &str) {
    eprintln!("FAILED at {stage}: {why}");
    println!("{{\"probe\":\"dnf5daemon\",\"error\":\"{stage}\"}}");
    std::process::exit(1);
}

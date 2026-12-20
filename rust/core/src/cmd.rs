//! Running external commands: captured (with timeout) for queries, plus the shared
//! description of mutating commands (`Cmd`) that the UI streams into its activity panel.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Output {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// Set when the program couldn't be started at all.
    pub error: Option<String>,
}

pub fn which(bin: &str) -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').any(|d| std::path::Path::new(d).join(bin).is_file())
}

/// `dnf5` when present, else `dnf`.
pub fn dnf_bin() -> &'static str {
    static BIN: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    BIN.get_or_init(|| if which("dnf5") { "dnf5" } else { "dnf" })
}

/// `SYZYGY_TRACE=1` prints every spawned command with its duration to stderr (for finding
/// repeated or slow process spawns). Off by default.
pub fn trace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SYZYGY_TRACE").is_ok_and(|v| !v.is_empty() && v != "0"))
}

pub fn trace(msg: &str) {
    if trace_enabled() { eprintln!("[trace {:>8.3}s] {msg}", START.get_or_init(Instant::now).elapsed().as_secs_f64()); }
}
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Run `argv`, capture stdout/stderr, kill it after `timeout`. Never blocks forever, never panics.
pub fn run(argv: &[&str], timeout: Duration) -> Output {
    run_with_env(argv, timeout, &[])
}

/// Like [`run`], with extra environment variables (e.g. `LC_ALL=C` for parseable output).
pub fn run_with_env(argv: &[&str], timeout: Duration, env: &[(&str, &str)]) -> Output {
    let Some((program, args)) = argv.split_first() else {
        return Output { error: Some("empty command".into()), ..Default::default() };
    };
    let t0 = Instant::now();
    let mut child = match Command::new(program).args(args).envs(env.iter().copied()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return Output { error: Some(format!("Command not found: {program} ({e})")), code: Some(127), ..Default::default() },
    };
    // Drain both pipes on threads so a chatty command can't fill the pipe and stall.
    let mut out_pipe = child.stdout.take().expect("piped");
    let mut err_pipe = child.stderr.take().expect("piped");
    let t_out = std::thread::spawn(move || { let mut s = String::new(); let _ = out_pipe.read_to_string(&mut s); s });
    let t_err = std::thread::spawn(move || { let mut s = String::new(); let _ = err_pipe.read_to_string(&mut s); s });
    let deadline = Instant::now() + timeout;
    let (mut timed_out, mut code) = (false, None);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => { code = status.code(); break; }
            Ok(None) if Instant::now() >= deadline => { let _ = child.kill(); let _ = child.wait(); timed_out = true; break; }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break,
        }
    }
    let stdout = t_out.join().unwrap_or_default();
    let stderr = t_err.join().unwrap_or_default();
    if trace_enabled() { trace(&format!("ran {} ({} ms, code {:?}{})", argv.join(" "), t0.elapsed().as_millis(), code, if timed_out { ", TIMED OUT" } else { "" })); }
    Output { ok: code == Some(0) && !timed_out, code, stdout, stderr, timed_out, error: None }
}

/// A mutating command for the activity panel. RPM transactions need `pkexec`; Flatpak
/// authorizes through its own polkit helper and must not be wrapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub argv: Vec<String>,
    pub pkexec: bool,
}

impl Cmd {
    pub fn rpm(args: &[&str]) -> Self {
        let mut argv = vec![dnf_bin().to_string()];
        argv.extend(args.iter().map(|s| s.to_string()));
        Self { argv, pkexec: true }
    }
    pub fn flatpak(args: &[&str]) -> Self {
        let mut argv = vec!["flatpak".to_string()];
        argv.extend(args.iter().map(|s| s.to_string()));
        Self { argv, pkexec: false }
    }
    /// Any program as root via pkexec.
    pub fn root(args: &[&str]) -> Self { Self { argv: args.iter().map(|s| s.to_string()).collect(), pkexec: true } }
    /// Any program as the current user.
    pub fn user(args: &[&str]) -> Self { Self { argv: args.iter().map(|s| s.to_string()).collect(), pkexec: false } }
    pub fn with(mut self, extra: impl IntoIterator<Item = String>) -> Self {
        self.argv.extend(extra);
        self
    }
    /// Human-readable echo for the output window.
    pub fn display(&self) -> String {
        let quoted: Vec<String> = self.argv.iter().map(|a| if a.contains(' ') { format!("'{a}'") } else { a.clone() }).collect();
        format!("$ {}{}", if self.pkexec { "pkexec " } else { "" }, quoted.join(" "))
    }
    /// The real argv (with `pkexec` prepended when needed).
    pub fn full_argv(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.pkexec { v.push("pkexec".to_string()); }
        v.extend(self.argv.clone());
        v
    }
}

/// Why a finished command failed, in words (pkexec exit codes: 126 dismissed, 127 not authorized).
pub fn explain_exit(cmd: &Cmd, code: Option<i32>) -> Option<String> {
    match code {
        Some(0) => None,
        Some(126) if cmd.pkexec => Some("Authentication was dismissed".into()),
        Some(127) if cmd.pkexec => Some("Not authorized, or the program wasn't found".into()),
        Some(c) => Some(format!("{} exited with code {c}", cmd.argv.first().map_or("The command", String::as_str))),
        None => Some("The command was stopped by a signal".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_and_reports() {
        let o = run(&["sh", "-c", "echo hi; echo err >&2; exit 3"], Duration::from_secs(5));
        assert_eq!((o.ok, o.code), (false, Some(3)));
        assert_eq!((o.stdout.trim(), o.stderr.trim()), ("hi", "err"));
    }

    #[test]
    fn times_out_and_missing_program() {
        let t = Instant::now();
        let o = run(&["sleep", "5"], Duration::from_millis(150));
        assert!(o.timed_out && !o.ok && t.elapsed() < Duration::from_secs(3));
        let m = run(&["definitely-not-a-program-xyz"], Duration::from_secs(1));
        assert_eq!(m.code, Some(127));
        assert!(m.error.unwrap().contains("Command not found"));
    }

    #[test]
    fn large_output_does_not_deadlock() {
        let o = run(&["sh", "-c", "head -c 500000 /dev/zero | tr '\\0' x"], Duration::from_secs(10));
        assert!(o.ok && o.stdout.len() == 500_000);
    }

    #[test]
    fn pkexec_rules() {
        let c = Cmd { argv: vec!["dnf5".into(), "install".into()], pkexec: true };
        assert_eq!(c.full_argv()[0], "pkexec");
        assert_eq!(explain_exit(&c, Some(126)).unwrap(), "Authentication was dismissed");
        let f = Cmd::flatpak(&["update"]);
        assert!(!f.pkexec && f.full_argv()[0] == "flatpak");
        assert!(explain_exit(&f, Some(126)).unwrap().contains("exited with code 126"));
        assert_eq!(explain_exit(&c, Some(0)), None);
    }
}

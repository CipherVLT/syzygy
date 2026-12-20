//! Embeds the git commit the binary was built from (shown in Maintenance → Syzygy and used to
//! detect updates). `SYZYGY_COMMIT` overrides it (the self-updater builds from a tarball).
fn main() {
    let commit = std::env::var("SYZYGY_COMMIT").ok().filter(|c| !c.is_empty()).or_else(|| {
        let out = std::process::Command::new("git").args(["rev-parse", "--short=7", "HEAD"]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }).unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=SYZYGY_BUILD_COMMIT={commit}");
    println!("cargo:rerun-if-env-changed=SYZYGY_COMMIT");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs/heads");
}

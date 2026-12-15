//! Records the git commit Polaris is built from (`POLARIS_COMMIT`), for the
//! updater. An already set `POLARIS_COMMIT` wins; outside a checkout it stays unset.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=POLARIS_COMMIT");
    let log = Path::new("../../.git/logs/HEAD");
    if log.exists() {
        println!("cargo:rerun-if-changed=../../.git/logs/HEAD");
    }
    if std::env::var_os("POLARIS_COMMIT").is_some() {
        return;
    }
    let out = Command::new("git").args(["rev-parse", "HEAD"]).output();
    if let Ok(out) = out {
        let commit = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if out.status.success() && commit.len() >= 7 {
            println!("cargo:rustc-env=POLARIS_COMMIT={commit}");
        }
    }
}

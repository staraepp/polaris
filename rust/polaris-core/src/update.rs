//! Updating Polaris itself from its GitHub repository: a private clone in the
//! data folder (`<home>/source`) is brought to the latest `main`, built with
//! the user's own `cargo`, and the new `polaris` replaces the running one.
//! Nothing runs until the user asks; only git talks to the network.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

pub const REPO: &str = "https://github.com/staraepp/polaris.git";
const BRANCH: &str = "main";
/// A first release build takes a few minutes; a slow machine gets more.
const BUILD_LIMIT: Duration = Duration::from_secs(40 * 60);

/// The commit this binary was built from, when the build knew it.
pub const BUILT_FROM: Option<&str> = option_env!("POLARIS_COMMIT");

pub fn source_dir() -> PathBuf {
    crate::store::home_dir().join("source")
}

/// The commit of the last update installed through Polaris, if any.
fn installed_file() -> PathBuf {
    source_dir().join(".polaris-installed")
}

pub fn current_commit() -> Option<String> {
    std::fs::read_to_string(installed_file()).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).or_else(|| BUILT_FROM.map(str::to_owned))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// The newest commit on `main`.
    pub latest: String,
    /// Subjects of the commits newer than this build, newest first (empty when up to date).
    pub newer: Vec<String>,
    /// This build's commit is unknown, so it cannot say how far behind it is.
    pub unknown_base: bool,
}

async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = crate::platform::acmd("git").arg("-C").arg(dir).args(args).output().await.context("git is not installed")?;
    if !out.status.success() {
        bail!("git {}: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Clones the repository once (without file history, to keep it small), then fetches `main`.
async fn fetch() -> Result<PathBuf> {
    let dir = source_dir();
    if !dir.join(".git").is_dir() {
        std::fs::create_dir_all(&dir).context("could not create the source folder")?;
        let out = crate::platform::acmd("git")
            .args(["clone", "--filter=blob:none", "--branch", BRANCH, REPO])
            .arg(&dir)
            .output()
            .await
            .context("git is not installed")?;
        if !out.status.success() {
            bail!("Could not download Polaris: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
    } else {
        git(&dir, &["fetch", "origin", BRANCH]).await?;
    }
    Ok(dir)
}

/// Looks for a newer Polaris on GitHub.
pub async fn check() -> Result<Check> {
    let dir = fetch().await?;
    let remote = format!("origin/{BRANCH}");
    let latest = git(&dir, &["rev-parse", &remote]).await?;
    let base = current_commit();
    let known = match &base {
        Some(b) => git(&dir, &["cat-file", "-e", &format!("{b}^{{commit}}")]).await.is_ok(),
        None => false,
    };
    let newer = match (&base, known) {
        (Some(b), true) => git(&dir, &["log", "--format=%s", &format!("{b}..{remote}")]).await?.lines().map(str::to_owned).collect(),
        _ => vec![],
    };
    Ok(Check { latest, newer, unknown_base: !known })
}

/// Where `cargo` is: on `PATH`, else rustup's usual folder.
fn cargo() -> Option<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_default();
    crate::sandbox::find_in_path("cargo", &path).or_else(|| {
        let p = crate::platform::home().join(".cargo").join("bin").join(if cfg!(windows) { "cargo.exe" } else { "cargo" });
        p.is_file().then_some(p)
    })
}

/// The running program's file. Linux marks a replaced binary "(deleted)".
pub fn running_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("cannot tell where Polaris runs from")?;
    let s = exe.to_string_lossy();
    Ok(PathBuf::from(s.strip_suffix(" (deleted)").unwrap_or(&s).to_owned()))
}

/// Why this copy cannot replace itself, if it cannot.
pub fn blocker() -> Option<&'static str> {
    if std::env::var_os("APPIMAGE").is_some() {
        return Some("This is the AppImage: download the new one from the releases page instead.");
    }
    if cfg!(target_os = "macos") && running_exe().is_ok_and(|e| e.to_string_lossy().contains(".app/")) {
        return Some("This is the macOS app: download the new disk image from the releases page instead.");
    }
    None
}

/// Brings the clone to the latest `main`, builds it and puts the new program
/// in place of the running one. Returns the path to start again.
pub async fn install(lines: UnboundedSender<String>) -> Result<PathBuf> {
    if let Some(why) = blocker() {
        bail!("{why}");
    }
    let cargo = cargo().context("Rust's cargo was not found. Install Rust from rustup.rs, then try again.")?;
    let _ = lines.send("Downloading the latest Polaris…".into());
    let dir = fetch().await?;
    // The clone is Polaris's own: make it exactly origin/main.
    git(&dir, &["reset", "--hard", &format!("origin/{BRANCH}")]).await?;
    let commit = git(&dir, &["rev-parse", "HEAD"]).await?;
    let _ = lines.send(format!("Building {} (this takes a few minutes)…", &commit[..commit.len().min(10)]));
    let mut c = crate::platform::acmd(&cargo);
    c.args(["build", "--release", "--locked", "-p", "polaris-app"]).current_dir(dir.join("rust")).env("POLARIS_COMMIT", &commit);
    if let Some(bin) = cargo.parent() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        c.env("PATH", std::env::join_paths(std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&path))).unwrap_or(path));
    }
    crate::setup::stream_for(c, &lines, BUILD_LIMIT).await?;
    let built = dir.join("rust").join("target").join("release").join(if cfg!(windows) { "polaris.exe" } else { "polaris" });
    if !built.is_file() {
        bail!("The build finished but made no program at {}.", built.display());
    }
    let exe = running_exe()?;
    replace(&built, &exe)?;
    std::fs::write(installed_file(), &commit).ok();
    let _ = lines.send(format!("Installed to {}.", exe.display()));
    Ok(exe)
}

/// Copies `new` next to `exe`, then moves it over `exe`. A running program
/// keeps its old file open, so this works while Polaris runs; Windows needs
/// the old one moved aside first.
fn replace(new: &Path, exe: &Path) -> Result<()> {
    let staged = exe.with_extension("update");
    std::fs::copy(new, &staged).with_context(|| format!("could not write next to {}", exe.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    }
    if cfg!(windows) {
        let old = exe.with_extension("old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).context("could not move the running program aside")?;
    }
    std::fs::rename(&staged, exe).with_context(|| format!("could not replace {}", exe.display()))?;
    Ok(())
}

/// Starts the new program with the same arguments. The caller has saved, and then quits.
pub fn restart(exe: &Path) -> Result<()> {
    crate::instance::release();
    let started = crate::platform::cmd(exe).args(std::env::args_os().skip(1)).spawn();
    if started.is_err() {
        // This window goes on.
        let _ = crate::instance::claim(None);
    }
    started.context("could not start the new Polaris")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_swaps_the_file() {
        let dir = std::env::temp_dir().join(format!("polaris-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (new, exe) = (dir.join("built"), dir.join("polaris"));
        std::fs::write(&new, "new").unwrap();
        std::fs::write(&exe, "old").unwrap();
        replace(&new, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        assert!(!dir.join("polaris.update").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

//! One window for each Polaris folder. A window keeps the whole state in memory and saves all of
//! it, so a second one would put its older copy over the first one's work. Starting Polaris again
//! hands the folder it was given to the window that is open, and ends.

use crate::store::{home_dir, private_dir, write_private};
use anyhow::{Context, Result, bail};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The locked file while this process has the window (nothing where files cannot be locked). The
/// system unlocks it when the process ends, however that happens.
struct Lock(Option<File>);

static HELD: Mutex<Option<Lock>> = Mutex::new(None);

/// How long a window gets to answer, or to finish closing.
const PATIENCE: Duration = Duration::from_secs(10);

/// Whether this process may open its window. When another Polaris has one, that one comes to the
/// front, with `folder` open. An error means that it is there but does not answer.
pub fn claim(folder: Option<&Path>) -> Result<bool> {
    let lock = lock_or_ask(&home_dir(), folder, PATIENCE)?;
    let ours = lock.is_some();
    *HELD.lock().unwrap() = lock;
    Ok(ours)
}

/// Lets another Polaris have the window. Nothing may be saved after this.
pub fn release() {
    if let Some(Lock(Some(file))) = HELD.lock().unwrap().take() {
        let _ = file.unlock();
    }
}

/// What another launch asked of this window since the last look: to come to the front, and maybe to
/// open a folder.
pub fn asked() -> Option<Option<PathBuf>> {
    take_request(&home_dir())
}

fn request(home: &Path) -> PathBuf {
    home.join("open-request.json")
}

fn take_request(home: &Path) -> Option<Option<PathBuf>> {
    let text = std::fs::read(request(home)).ok()?;
    // One that cannot be taken away would come back every time.
    std::fs::remove_file(request(home)).ok()?;
    serde_json::from_slice(&text).ok()
}

/// The lock, or `None` when another process has the window and took the request.
fn lock_or_ask(home: &Path, folder: Option<&Path>, patience: Duration) -> Result<Option<Lock>> {
    let start = Instant::now();
    let mut asked = false;
    loop {
        if let Some(lock) = try_lock(home) {
            // Nobody is left to answer it.
            let _ = std::fs::remove_file(request(home));
            return Ok(Some(lock));
        }
        if !asked {
            // From here, as the other process has a folder of its own to start from.
            let folder = folder.and_then(|f| f.canonicalize().ok());
            let new = home.join(format!("open-request.{}", std::process::id()));
            write_private(&new, &serde_json::to_vec(&folder).unwrap_or_else(|_| b"null".to_vec()))
                .and_then(|_| std::fs::rename(&new, request(home)))
                .context("Polaris is already running and could not be told to come to the front")?;
            asked = true;
        } else if !request(home).exists() {
            return Ok(None);
        }
        if start.elapsed() >= patience {
            let _ = std::fs::remove_file(request(home));
            bail!("Polaris is already running but does not answer. Close it, then start it again.");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `None` when another process has it.
fn try_lock(home: &Path) -> Option<Lock> {
    // Windows only locks a file that is open for reading or writing.
    let open = |_| File::options().read(true).write(true).create(true).truncate(false).open(home.join("polaris.lock"));
    let file = private_dir(home).and_then(open);
    let Ok(file) = file else { return Some(Lock(None)) };
    match file.try_lock() {
        Ok(()) => Some(Lock(Some(file))),
        Err(TryLockError::WouldBlock) => None,
        // Some network disks cannot lock: better to start without it than not at all.
        Err(TryLockError::Error(_)) => Some(Lock(None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_launch_hands_its_folder_over_and_a_closed_window_makes_room() {
        let home = std::env::temp_dir().join(crate::model::new_id("polaris-test-instance"));
        let folder = home.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        let soon = Duration::from_secs(20);
        // A request nobody took is not one for the next window.
        std::fs::write(request(&home), "null").unwrap();
        let first = lock_or_ask(&home, None, Duration::ZERO).unwrap().expect("no other window");
        assert_eq!(take_request(&home), None);

        // The first window is slow to answer: the second launch gives up and leaves nothing behind.
        assert!(lock_or_ask(&home, Some(&folder), Duration::ZERO).is_err());
        assert_eq!(take_request(&home), None);

        std::thread::scope(|s| {
            let window = s.spawn(|| {
                loop {
                    if let Some(request) = take_request(&home) {
                        return request;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            });
            assert!(lock_or_ask(&home, Some(&folder), soon).unwrap().is_none(), "the first window took it");
            assert_eq!(window.join().unwrap(), Some(folder.canonicalize().unwrap()));
        });

        // Started again while the first window closes.
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                drop(first);
            });
            assert!(lock_or_ask(&home, None, soon).unwrap().is_some());
        });
        assert_eq!(take_request(&home), None);
        std::fs::remove_dir_all(&home).unwrap();
    }
}

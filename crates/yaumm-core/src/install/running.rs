//! Finds and quits running apps.

use std::io;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use crate::tr;

const QUIT_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(300);

pub trait RunningApps {
    fn is_running(&self, app: &Path) -> io::Result<bool>;
    /// Asks the app to quit, as the menu does. Returns whether it did.
    /// It may refuse, e.g. because of unsaved documents.
    fn quit(&self, app: &Path) -> io::Result<bool>;
}

#[derive(Debug, Default)]
pub struct SystemRunningApps;

impl RunningApps for SystemRunningApps {
    fn is_running(&self, app: &Path) -> io::Result<bool> {
        let output = Command::new("/bin/ps").args(["-axo", "comm="]).output()?;
        if !output.status.success() {
            return Err(io::Error::other(tr!(
                "Running apps could not be determined",
                "Laufende Programme nicht ermittelbar"
            )));
        }
        Ok(contains_app(&String::from_utf8_lossy(&output.stdout), app))
    }

    fn quit(&self, app: &Path) -> io::Result<bool> {
        // The path is passed as an argument, so that it is never read as code.
        Command::new("/usr/bin/osascript")
            .args(["-e", "on run argv"])
            .args(["-e", "tell application (item 1 of argv) to quit"])
            .args(["-e", "end run"])
            .arg(app)
            .output()?;
        let start = Instant::now();
        while self.is_running(app)? {
            if start.elapsed() > QUIT_TIMEOUT {
                return Ok(false);
            }
            thread::sleep(POLL_INTERVAL);
        }
        Ok(true)
    }
}

/// Background helpers inside the bundle count as well.
fn contains_app(processes: &str, app: &Path) -> bool {
    processes
        .lines()
        .any(|process| Path::new(process.trim()).starts_with(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_processes_inside_the_app_count() {
        let processes = "/sbin/launchd\n/Applications/VLC.app/Contents/MacOS/VLC\n";
        assert!(contains_app(processes, Path::new("/Applications/VLC.app")));
        assert!(!contains_app(processes, Path::new("/Applications/VL.app")));
        assert!(!contains_app(processes, Path::new("/Users/x/VLC.app")));
    }
}

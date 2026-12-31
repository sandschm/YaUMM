//! Replaces an app bundle without ever leaving the user without one.
//!
//! The new version is copied next to the old one and checked there. Then both
//! trade places in a single step of the file system. Whenever the process is
//! interrupted, the original path holds a complete app: the old or the new.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use tempfile::TempDir;

use super::backup::{Backup, BackupStore};
use super::{InstallError, RunningApps};
use crate::custom::OWN_BUNDLE_ID;
use crate::inventory;
use crate::signature;
use crate::tr;
use crate::version::Version;

const STAGING_PREFIX: &str = ".yaumm-staging-";
/// Marks a staging folder whose content must not be thrown away.
const READY_MARK: &str = "ready";
const STAGED_APP: &str = "content";
const LOCK_FILE: &str = ".lock";

/// Decides whether an app may take the place of another one.
pub trait BundleInspector {
    /// `team` is the publisher that the download was verified with.
    fn approve(&self, app: &Path, team: Option<&str>) -> Result<(), InstallError>;
}

/// Checks signature and system requirements with the tools of macOS.
#[derive(Debug)]
pub struct AppleInspector {
    system: String,
}

impl AppleInspector {
    /// `system` is the version of macOS, e.g. `27.3`.
    pub fn new(system: impl Into<String>) -> Self {
        Self {
            system: system.into(),
        }
    }
}

impl BundleInspector for AppleInspector {
    fn approve(&self, app: &Path, team: Option<&str>) -> Result<(), InstallError> {
        let minimum = inventory::minimum_system(app);
        if let Some(minimum) = minimum.as_deref()
            && Version::parse(minimum) > Version::parse(&self.system)
        {
            return Err(InstallError::Refused(tr!(
                "The new version needs at least macOS {minimum}",
                "Die neue Version braucht mindestens macOS {minimum}"
            )));
        }
        let Some(team) = team else {
            return Ok(());
        };
        if signature::valid_team(app)?.as_deref() != Some(team) {
            return Err(InstallError::Refused(tr!(
                "The signature of the new version is not valid",
                "Die Signatur der neuen Version ist nicht gültig"
            )));
        }
        // The mark of a download would make macOS run the app from a random
        // read-only folder. It is only removed after the same check that
        // macOS performs at the first start.
        if signature::is_accepted_by_gatekeeper(app)? {
            remove_quarantine(app)?;
        }
        Ok(())
    }
}

/// Files without the mark make the tool fail, which is of no concern here.
fn remove_quarantine(app: &Path) -> io::Result<()> {
    Command::new("/usr/bin/xattr")
        .args(["-d", "-r", "com.apple.quarantine"])
        .arg(app)
        .stderr(Stdio::null())
        .status()?;
    Ok(())
}

pub struct AppReplacer {
    backups: BackupStore,
    inspector: Box<dyn BundleInspector>,
    running: Box<dyn RunningApps>,
}

impl AppReplacer {
    pub fn new(
        backups: BackupStore,
        inspector: impl BundleInspector + 'static,
        running: impl RunningApps + 'static,
    ) -> Self {
        Self {
            backups,
            inspector: Box::new(inspector),
            running: Box::new(running),
        }
    }

    /// Puts a copy of `source` in the place of `target`.
    pub fn replace(
        &self,
        source: &Path,
        target: &Path,
        team: Option<&str>,
    ) -> Result<Backup, InstallError> {
        let _lock = self.lock()?;
        self.ensure_replaceable(source, target)?;
        let parent = target.parent().ok_or_else(|| {
            InstallError::NotPossible(tr!("Invalid location", "Ungültiger Speicherort"))
        })?;
        self.recover(parent)?;

        let staging = TempDir::with_prefix_in(STAGING_PREFIX, parent)?;
        let staged = staging.path().join(STAGED_APP);
        copy_bundle(source, &staged)?;
        self.inspector.approve(&staged, team)?;
        self.ensure_not_running(target)?;

        // From here on the staging folder holds something valuable.
        let ready = staging.path().join(READY_MARK);
        fs::write(&ready, target.as_os_str().as_encoded_bytes())?;
        let staging = staging.keep();
        if let Err(error) = exchange(&staged, target) {
            fs::remove_dir_all(&staging)?;
            return Err(error.into());
        }
        if let Err(error) = self.inspector.approve(target, team) {
            exchange(&staged, target)?;
            fs::remove_dir_all(&staging)?;
            return Err(error);
        }
        let backup = self.backups.take(&staged, target)?;
        fs::remove_dir_all(&staging)?;
        Ok(backup)
    }

    /// Brings back a kept version. The current one becomes a backup itself.
    pub fn restore(&self, backup: &Backup) -> Result<Backup, InstallError> {
        self.replace(&backup.content(), backup.original_path(), None)
    }

    fn lock(&self) -> Result<Lock, InstallError> {
        fs::create_dir_all(self.backups.folder())?;
        let file = File::create(self.backups.folder().join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock(file)),
            Err(TryLockError::WouldBlock) => Err(InstallError::Busy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    fn ensure_replaceable(&self, source: &Path, target: &Path) -> Result<(), InstallError> {
        let expected = inventory::bundle_id(target);
        if expected.is_none() || inventory::bundle_id(source) != expected {
            return Err(InstallError::Refused(tr!(
                "The package contains a different app",
                "Das Paket enthält eine andere App"
            )));
        }
        self.ensure_not_running(target)
    }

    /// YaUMM cannot quit while it replaces itself. It loads nothing from its
    /// bundle later on, so it keeps running from the old one in the backups.
    fn ensure_not_running(&self, target: &Path) -> Result<(), InstallError> {
        if !is_yaumm(target) && self.running.is_running(target)? {
            return Err(InstallError::Running(display_name(target)));
        }
        Ok(())
    }

    /// Cleans up after an interrupted run. Incomplete copies are deleted,
    /// everything that could be the only copy of an app is kept as a backup.
    fn recover(&self, parent: &Path) -> io::Result<()> {
        for entry in fs::read_dir(parent)?.flatten() {
            let is_staging = entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGING_PREFIX);
            if !is_staging || !entry.file_type()?.is_dir() {
                continue;
            }
            let folder = entry.path();
            let app = folder.join(STAGED_APP);
            if let Ok(target) = fs::read_to_string(folder.join(READY_MARK))
                // Empty if the run ended while writing, i.e. before the exchange.
                && !target.is_empty()
                && app.exists()
            {
                self.backups.take(&app, Path::new(&target))?;
            }
            // The copying tool of a killed run may still be writing here. What
            // is left then gets removed the next time.
            let _ = fs::remove_dir_all(&folder);
        }
        Ok(())
    }
}

pub(super) fn is_yaumm(app: &Path) -> bool {
    inventory::bundle_id(app).as_deref() == Some(OWN_BUNDLE_ID)
}

/// Keeps other installations out until it is dropped.
#[derive(Debug)]
struct Lock(File);

impl Drop for Lock {
    /// Closing the file is not enough: a program that another thread starts at
    /// the same moment briefly holds a copy of it, and with it the lock.
    fn drop(&mut self) {
        // If this fails, closing the file still releases the lock.
        let _ = self.0.unlock();
    }
}

/// Lets two paths trade places. APFS does this in one indivisible step.
fn exchange(a: &Path, b: &Path) -> io::Result<()> {
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE)?;
    Ok(())
}

/// Copies an app including its links, permissions and attributes.
fn copy_bundle(source: &Path, target: &Path) -> Result<(), InstallError> {
    let output = Command::new("/usr/bin/ditto")
        .args([source, target])
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(InstallError::Refused(tr!(
            "Copying failed: {message}",
            "Kopieren fehlgeschlagen: {message}"
        )))
    }
}

fn display_name(app: &Path) -> String {
    app.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;

    use super::*;

    /// Refuses at the given call and accepts everything else.
    pub(crate) struct FakeInspector {
        pub refuses_at: Option<u32>,
        calls: Cell<u32>,
    }

    impl FakeInspector {
        pub(crate) fn new(refuses_at: Option<u32>) -> Self {
            Self {
                refuses_at,
                calls: Cell::new(0),
            }
        }
    }

    impl BundleInspector for FakeInspector {
        fn approve(&self, _: &Path, _: Option<&str>) -> Result<(), InstallError> {
            self.calls.set(self.calls.get() + 1);
            if Some(self.calls.get()) == self.refuses_at {
                Err(InstallError::Refused("Test".to_owned()))
            } else {
                Ok(())
            }
        }
    }

    pub(crate) struct FakeRunning(pub bool);

    impl RunningApps for FakeRunning {
        fn is_running(&self, _: &Path) -> io::Result<bool> {
            Ok(self.0)
        }
        fn quit(&self, _: &Path) -> io::Result<bool> {
            Ok(true)
        }
    }

    pub(crate) fn create_app(path: &Path, bundle_id: &str, version: &str) {
        let contents = path.join("Contents");
        fs::create_dir_all(&contents).unwrap();
        let info = format!(
            r#"<?xml version="1.0"?><plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>{bundle_id}</string>
            <key>LSMinimumSystemVersion</key><string>15.0</string>
            <key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
        );
        fs::write(contents.join("Info.plist"), info).unwrap();
    }

    struct Scene {
        folder: TempDir,
        source: PathBuf,
        target: PathBuf,
    }

    impl Scene {
        fn new() -> Self {
            let folder = TempDir::new().unwrap();
            let source = folder.path().join("download/Demo.app");
            let target = folder.path().join("Applications/Demo.app");
            create_app(&source, "x.demo", "2.0");
            create_app(&target, "x.demo", "1.0");
            Self {
                folder,
                source,
                target,
            }
        }

        fn backups(&self) -> BackupStore {
            BackupStore::new(self.folder.path().join("backups"))
        }

        fn replacer(&self, refuses_at: Option<u32>, is_running: bool) -> AppReplacer {
            AppReplacer::new(
                self.backups(),
                FakeInspector::new(refuses_at),
                FakeRunning(is_running),
            )
        }

        fn installed_version(&self) -> String {
            inventory::read_app(&self.target).version.unwrap()
        }

        fn leftovers(&self) -> usize {
            fs::read_dir(self.target.parent().unwrap()).unwrap().count() - 1
        }
    }

    #[test]
    fn old_version_becomes_a_backup_and_can_be_restored() {
        let scene = Scene::new();
        let replacer = scene.replacer(None, false);
        let backup = replacer
            .replace(&scene.source, &scene.target, None)
            .unwrap();
        assert_eq!(scene.installed_version(), "2.0");
        assert_eq!(backup.version(), Some("1.0"));
        assert_eq!(scene.backups().list(), std::slice::from_ref(&backup));
        assert_eq!(scene.leftovers(), 0);

        let newer = replacer.restore(&backup).unwrap();
        assert_eq!(scene.installed_version(), "1.0");
        assert_eq!(newer.version(), Some("2.0"));
        assert_eq!(scene.backups().list().len(), 2);
    }

    #[test]
    fn refusal_before_and_after_the_exchange_keeps_the_old_version() {
        for refuses_at in [1, 2] {
            let scene = Scene::new();
            let result =
                scene
                    .replacer(Some(refuses_at), false)
                    .replace(&scene.source, &scene.target, None);
            assert!(matches!(result, Err(InstallError::Refused(_))));
            assert_eq!(scene.installed_version(), "1.0");
            assert_eq!(scene.leftovers(), 0);
            assert!(scene.backups().list().is_empty());
        }
    }

    #[test]
    fn running_or_different_apps_are_not_touched() {
        let scene = Scene::new();
        let result = scene
            .replacer(None, true)
            .replace(&scene.source, &scene.target, None);
        assert!(matches!(result, Err(InstallError::Running(_))));
        create_app(&scene.source, "x.other", "2.0");
        let result = scene
            .replacer(None, false)
            .replace(&scene.source, &scene.target, None);
        assert!(matches!(result, Err(InstallError::Refused(_))));
        assert_eq!(scene.installed_version(), "1.0");
        assert_eq!(scene.leftovers(), 0);
    }

    #[test]
    fn yaumm_replaces_itself_while_it_is_running() {
        let scene = Scene::new();
        create_app(&scene.source, OWN_BUNDLE_ID, "2.0");
        create_app(&scene.target, OWN_BUNDLE_ID, "1.0");
        let replacer = scene.replacer(None, true);
        let backup = replacer
            .replace(&scene.source, &scene.target, None)
            .unwrap();
        assert_eq!(scene.installed_version(), "2.0");
        assert_eq!(backup.version(), Some("1.0"));
    }

    #[test]
    fn leftovers_of_a_crash_are_kept_if_they_are_valuable() {
        let scene = Scene::new();
        let parent = scene.target.parent().unwrap();
        let partial = parent.join(".yaumm-staging-a");
        create_app(&partial.join(STAGED_APP), "x.demo", "2.0");
        let exchanged = parent.join(".yaumm-staging-b");
        create_app(&exchanged.join(STAGED_APP), "x.demo", "0.9");
        fs::write(
            exchanged.join(READY_MARK),
            scene.target.as_os_str().as_encoded_bytes(),
        )
        .unwrap();

        scene
            .replacer(None, false)
            .replace(&scene.source, &scene.target, None)
            .unwrap();
        let mut versions: Vec<_> = scene
            .backups()
            .list()
            .iter()
            .map(|backup| backup.version().unwrap().to_owned())
            .collect();
        versions.sort();
        assert_eq!(versions, ["0.9", "1.0"]);
        assert_eq!(scene.leftovers(), 0);
    }

    #[test]
    fn two_installations_do_not_interfere() {
        let scene = Scene::new();
        let replacer = scene.replacer(None, false);
        let _lock = replacer.lock().unwrap();
        let result = scene
            .replacer(None, false)
            .replace(&scene.source, &scene.target, None);
        assert!(matches!(result, Err(InstallError::Busy)));
    }

    #[test]
    fn lock_is_released_although_a_copy_of_the_file_is_open() {
        let scene = Scene::new();
        let replacer = scene.replacer(None, false);
        let lock = replacer.lock().unwrap();
        let _copy = lock.0.try_clone().unwrap();
        drop(lock);
        assert!(replacer.lock().is_ok());
    }

    #[test]
    fn apps_for_newer_systems_are_refused() {
        let scene = Scene::new();
        assert!(
            AppleInspector::new("27.3")
                .approve(&scene.source, None)
                .is_ok()
        );
        assert!(
            AppleInspector::new("14.7")
                .approve(&scene.source, None)
                .is_err()
        );
        let unsigned = AppleInspector::new("27.3").approve(&scene.source, Some("AAAAAAAAAA"));
        assert!(matches!(unsigned, Err(InstallError::Refused(_))));
    }
}

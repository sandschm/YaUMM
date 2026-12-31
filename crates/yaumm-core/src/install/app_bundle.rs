//! Installs apps from disk images, archives and installer packages.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::handover::open;
use super::replacement::is_yaumm;
use super::{AppReplacer, InstallError, InstallOutcome, Installer, ProgramRunner};
use crate::check::CheckEntry;
use crate::fetch::{FetchedFile, Trust};
use crate::inventory;
use crate::package::{OpenedPackage, PackageFormat};
use crate::signature::SignatureVerdict;
use crate::tr;

/// Replaces apps of the user directly. Everything that needs more rights is
/// opened, so that macOS itself asks for permission.
pub struct AppBundleInstaller {
    replacer: AppReplacer,
    runner: Box<dyn ProgramRunner>,
}

impl AppBundleInstaller {
    pub fn new(replacer: AppReplacer, runner: impl ProgramRunner + 'static) -> Self {
        Self {
            replacer,
            runner: Box::new(runner),
        }
    }

    fn hand_over(&self, file: &Path) -> Result<InstallOutcome, InstallError> {
        self.runner.run(open().arg(file))?;
        Ok(InstallOutcome::HandedOver {
            hint: tr!(
                "Please finish in the window that macOS opened",
                "Bitte im geöffneten Fenster von macOS abschließen"
            ),
        })
    }

    fn install_file(
        &self,
        file: &FetchedFile,
        target: Option<&Path>,
    ) -> Result<InstallOutcome, InstallError> {
        if file.trust() != Trust::Verified {
            return Err(InstallError::NotPossible(tr!(
                "Not verified beyond doubt, so it can only be installed by hand: {}",
                "Nicht zweifelsfrei geprüft, deshalb nur von Hand installierbar: {}",
                file.path.display()
            )));
        }
        let format = PackageFormat::detect(&file.path)?.ok_or_else(|| {
            InstallError::NotPossible(tr!("Unknown package format", "Unbekanntes Paketformat"))
        })?;
        let target = match target {
            Some(target) if format != PackageFormat::Installer && is_own(target)? => target,
            _ => return self.hand_over(&file.path),
        };
        let package = OpenedPackage::open(&file.path, format)?;
        let bundle_id = inventory::bundle_id(target);
        let app = package
            .find_by_extension("app")
            .into_iter()
            .find(|app| bundle_id.is_some() && inventory::bundle_id(app) == bundle_id);
        let Some(app) = app else {
            // E.g. an image that contains an installer instead of the app.
            drop(package);
            return self.hand_over(&file.path);
        };
        let team = match &file.signature {
            SignatureVerdict::Expected { team } | SignatureVerdict::Signed { team } => {
                Some(team.as_str())
            }
            SignatureVerdict::NotComparable { .. } | SignatureVerdict::Rejected { .. } => None,
        };
        let backup = self.replacer.replace(&app, target, team)?;
        if is_yaumm(target) {
            return Ok(InstallOutcome::InstalledForNextStart);
        }
        Ok(InstallOutcome::Installed {
            backup: Some(backup.content()),
        })
    }
}

impl Installer for AppBundleInstaller {
    fn needs_files(&self) -> bool {
        true
    }

    fn install(
        &self,
        entry: &CheckEntry,
        files: &[FetchedFile],
    ) -> Result<InstallOutcome, InstallError> {
        // Installers in several parts are started through their first file.
        let file = files.first().ok_or_else(|| {
            InstallError::NotPossible(tr!("No file available", "Keine Datei vorhanden"))
        })?;
        if files.iter().any(|file| file.trust() == Trust::Rejected) {
            return Err(InstallError::NotPossible(tr!(
                "The file was rejected",
                "Die Datei wurde abgelehnt"
            )));
        }
        self.install_file(file, entry.path.as_deref())
    }
}

fn is_own(app: &Path) -> io::Result<bool> {
    Ok(fs::metadata(app)?.uid() == rustix::process::getuid().as_raw())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use tempfile::TempDir;

    use super::super::BackupStore;
    use super::super::replacement::tests::{FakeInspector, FakeRunning, create_app};
    use super::super::testing::{RecordingRunner, entry};
    use super::*;
    use crate::check::SourceKind;

    fn installer(folder: &Path) -> (AppBundleInstaller, RecordingRunner) {
        let runner = RecordingRunner::default();
        let replacer = AppReplacer::new(
            BackupStore::new(folder.join("backups")),
            FakeInspector::new(None),
            FakeRunning(false),
        );
        (AppBundleInstaller::new(replacer, runner.clone()), runner)
    }

    fn archive(folder: &Path, bundle_id: &str) -> PathBuf {
        let app = folder.join("new/Demo.app");
        create_app(&app, bundle_id, "2.0");
        let archive = folder.join("Demo-2.0.zip");
        let status = Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .args([&app, &archive])
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }

    fn file(path: PathBuf, has_checksum: bool) -> FetchedFile {
        FetchedFile {
            path,
            has_checksum,
            signature: SignatureVerdict::NotComparable {
                reason: String::new(),
            },
        }
    }

    fn installed(folder: &Path) -> CheckEntry {
        let target = folder.join("Applications/Demo.app");
        create_app(&target, "x.demo", "1.0");
        CheckEntry {
            path: Some(target),
            ..entry(SourceKind::Catalog, "demo")
        }
    }

    #[test]
    fn matching_app_is_replaced() {
        let folder = TempDir::new().unwrap();
        let entry = installed(folder.path());
        let (installer, runner) = installer(folder.path());
        let archive = archive(folder.path(), "x.demo");
        let outcome = installer.install(&entry, &[file(archive, true)]).unwrap();
        assert!(matches!(
            outcome,
            InstallOutcome::Installed { backup: Some(_) }
        ));
        let app = inventory::read_app(&entry.path.unwrap());
        assert_eq!(app.version.as_deref(), Some("2.0"));
        assert!(runner.0.borrow().is_empty());
    }

    #[test]
    fn packages_and_foreign_content_are_left_to_the_user() {
        let folder = TempDir::new().unwrap();
        let entry = installed(folder.path());
        let (installer, runner) = installer(folder.path());
        let package = folder.path().join("Demo.pkg");
        fs::write(&package, "xar!....").unwrap();
        let archive = archive(folder.path(), "x.other");
        for path in [package, archive] {
            let outcome = installer.install(&entry, &[file(path, true)]).unwrap();
            assert!(matches!(outcome, InstallOutcome::HandedOver { .. }));
        }
        assert_eq!(runner.0.borrow().len(), 2);
        let app = inventory::read_app(&entry.path.unwrap());
        assert_eq!(app.version.as_deref(), Some("1.0"));
    }

    #[test]
    fn unverified_files_are_never_installed() {
        let folder = TempDir::new().unwrap();
        let entry = installed(folder.path());
        let (installer, runner) = installer(folder.path());
        let archive = archive(folder.path(), "x.demo");
        assert!(installer.install(&entry, &[file(archive, false)]).is_err());
        assert!(installer.install(&entry, &[]).is_err());
        assert!(runner.0.borrow().is_empty());
    }
}

//! Updates through Homebrew, which stays in charge of its own packages.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{InstallError, InstallOutcome, Installer, ProgramRunner};
use crate::check::{CheckEntry, SourceKind, UpdateStatus};
use crate::fetch::FetchedFile;
use crate::tr;

pub struct HomebrewInstaller {
    brew: PathBuf,
    runner: Box<dyn ProgramRunner>,
}

impl HomebrewInstaller {
    pub fn new(brew: impl Into<PathBuf>, runner: impl ProgramRunner + 'static) -> Self {
        Self {
            brew: brew.into(),
            runner: Box::new(runner),
        }
    }

    /// Looks for the new version in Homebrew's own folders, e.g.
    /// `Cellar/btop/1.4.8` or `Caskroom/claude/1.2,abc`.
    fn has_new_version(&self, entry: &CheckEntry, package: &str) -> bool {
        let UpdateStatus::Outdated { latest, .. } = &entry.status else {
            return false;
        };
        let store = match entry.source {
            SourceKind::HomebrewFormula => "Cellar",
            _ => "Caskroom",
        };
        // `brew` itself is at `<prefix>/bin/brew`.
        let prefix = self.brew.parent().and_then(Path::parent);
        let Some(folder) = prefix.map(|prefix| prefix.join(store).join(package)) else {
            return false;
        };
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .any(|version| {
                let name = version.file_name().to_string_lossy().into_owned();
                name == *latest || name.split(',').next() == Some(latest)
            })
    }
}

impl Installer for HomebrewInstaller {
    fn needs_files(&self) -> bool {
        false
    }

    fn install(
        &self,
        entry: &CheckEntry,
        _: &[FetchedFile],
    ) -> Result<InstallOutcome, InstallError> {
        let package = entry.package.as_deref().ok_or_else(|| {
            InstallError::NotPossible(tr!("Package name unknown", "Paketname unbekannt"))
        })?;
        let kind = match entry.source {
            SourceKind::HomebrewFormula => "--formula",
            _ => "--cask",
        };
        let mut command = Command::new(&self.brew);
        command.args(["upgrade", kind, "--", package]);
        match self.runner.run(&mut command) {
            Ok(()) => Ok(InstallOutcome::Installed { backup: None }),
            // Homebrew also reports a failure if only the maintenance of other
            // packages went wrong afterwards.
            Err(InstallError::Command(_)) if self.has_new_version(entry, package) => {
                Ok(InstallOutcome::InstalledWithProblem {
                    hint: tr!(
                        "Homebrew then reports a problem with other packages, see above",
                        "Homebrew meldet danach ein Problem mit anderen Paketen, siehe oben"
                    ),
                })
            }
            Err(error) => Err(error),
        }
    }
}

/// For use without a terminal. Casks without an app install drivers and the
/// like, for which `sudo` asks for a password. They are handed to Terminal, so
/// that YaUMM never gets to see it.
pub struct WindowedHomebrewInstaller<R> {
    direct: HomebrewInstaller,
    runner: R,
}

impl<R: ProgramRunner + Clone + 'static> WindowedHomebrewInstaller<R> {
    pub fn new(brew: impl Into<PathBuf>, runner: R) -> Self {
        Self {
            direct: HomebrewInstaller::new(brew, runner.clone()),
            runner,
        }
    }
}

impl<R: ProgramRunner> Installer for WindowedHomebrewInstaller<R> {
    fn needs_files(&self) -> bool {
        false
    }

    fn install(
        &self,
        entry: &CheckEntry,
        files: &[FetchedFile],
    ) -> Result<InstallOutcome, InstallError> {
        let package = match (&entry.package, &entry.path) {
            (Some(package), None) if entry.source == SourceKind::Homebrew => package,
            _ => return self.direct.install(entry, files),
        };
        let script = terminal_script(&self.direct.brew, package)?;
        self.runner
            .run(Command::new("/usr/bin/open").arg(&script))?;
        Ok(InstallOutcome::HandedOver {
            hint: tr!("Please finish in Terminal", "Bitte im Terminal abschließen"),
        })
    }
}

/// Writes a script that Terminal opens. It removes itself when it starts.
fn terminal_script(brew: &Path, package: &str) -> Result<PathBuf, InstallError> {
    let is_plain = |text: &str| {
        text.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@+-._/".contains(c))
    };
    let brew = brew.to_string_lossy();
    if !is_plain(package) || !is_plain(&brew) {
        return Err(InstallError::NotPossible(tr!(
            "Invalid package name",
            "Ungültiger Paketname"
        )));
    }
    let script = tempfile::Builder::new()
        .prefix("yaumm-")
        .suffix(".command")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempfile()?;
    let text = format!("#!/bin/sh\nrm -- \"$0\"\n{brew} upgrade --cask -- {package}\n");
    fs::write(script.path(), text)?;
    let (_, path) = script.keep().map_err(|error| error.error)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::super::testing::{RecordingRunner, entry};
    use super::*;

    struct FailingRunner;

    impl ProgramRunner for FailingRunner {
        fn run(&self, _: &mut Command) -> Result<(), InstallError> {
            Err(InstallError::Command("brew".to_owned()))
        }
    }

    #[test]
    fn failure_after_the_update_is_told_apart_from_a_failed_update() {
        let prefix = TempDir::new().unwrap();
        let installer = HomebrewInstaller::new(prefix.path().join("bin/brew"), FailingRunner);
        let formula = entry(SourceKind::HomebrewFormula, "btop");
        let cask = entry(SourceKind::Homebrew, "warp");
        fs::create_dir_all(prefix.path().join("Cellar/btop/1.0")).unwrap();
        for entry in [&formula, &cask] {
            assert!(installer.install(entry, &[]).is_err());
        }
        fs::create_dir_all(prefix.path().join("Cellar/btop/2.0")).unwrap();
        fs::create_dir_all(prefix.path().join("Caskroom/warp/2.0,abc")).unwrap();
        for entry in [&formula, &cask] {
            let outcome = installer.install(entry, &[]).unwrap();
            assert!(matches!(
                outcome,
                InstallOutcome::InstalledWithProblem { .. }
            ));
        }
    }

    #[test]
    fn packages_that_need_a_password_are_handed_to_terminal() {
        let runner = RecordingRunner::default();
        let installer = WindowedHomebrewInstaller::new("/opt/homebrew/bin/brew", runner.clone());
        let driver = entry(SourceKind::Homebrew, "macfuse");
        let outcome = installer.install(&driver, &[]).unwrap();
        assert!(matches!(outcome, InstallOutcome::HandedOver { .. }));
        let opened = runner.0.borrow()[0].clone();
        let script = opened.strip_prefix("/usr/bin/open ").unwrap();
        let text = fs::read_to_string(script).unwrap();
        assert!(text.ends_with("\n/opt/homebrew/bin/brew upgrade --cask -- macfuse\n"));
        fs::remove_file(script).unwrap();

        let app = CheckEntry {
            path: Some(PathBuf::from("/Applications/Warp.app")),
            ..entry(SourceKind::Homebrew, "warp")
        };
        installer.install(&app, &[]).unwrap();
        assert!(runner.0.borrow()[1].starts_with("/opt/homebrew/bin/brew"));
        let harmful = entry(SourceKind::Homebrew, "x; rm -rf ~");
        assert!(installer.install(&harmful, &[]).is_err());
    }

    #[test]
    fn formulae_and_casks_are_told_apart() {
        let runner = RecordingRunner::default();
        let installer = HomebrewInstaller::new("/opt/homebrew/bin/brew", runner.clone());
        for (kind, package) in [
            (SourceKind::HomebrewFormula, "gh"),
            (SourceKind::Homebrew, "warp"),
        ] {
            installer.install(&entry(kind, package), &[]).unwrap();
        }
        assert_eq!(
            *runner.0.borrow(),
            [
                "/opt/homebrew/bin/brew upgrade --formula -- gh",
                "/opt/homebrew/bin/brew upgrade --cask -- warp"
            ]
        );
    }
}

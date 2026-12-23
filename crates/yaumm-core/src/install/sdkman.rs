//! Installs new versions through SDKMAN. Older versions stay.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{InstallError, InstallOutcome, Installer, ProgramRunner};
use crate::check::CheckEntry;
use crate::fetch::FetchedFile;
use crate::tr;

/// SDKMAN is a shell function. All values are passed as arguments, so that
/// they are never read as code. The last one answers whether the new version
/// becomes the default.
const SCRIPT: &str =
    r#"source "$1/bin/sdkman-init.sh" && printf '%s\n' "$4" | sdk install "$2" "$3""#;

pub struct SdkmanInstaller {
    directory: PathBuf,
    runner: Box<dyn ProgramRunner>,
}

impl SdkmanInstaller {
    pub fn new(directory: impl Into<PathBuf>, runner: impl ProgramRunner + 'static) -> Self {
        Self {
            directory: directory.into(),
            runner: Box::new(runner),
        }
    }

    /// Whether the version that is being updated is the current default.
    fn is_default(&self, candidate: &str, installed: Option<&Path>) -> bool {
        let link = self
            .directory
            .join("candidates")
            .join(candidate)
            .join("current");
        match (fs::canonicalize(link), installed.map(fs::canonicalize)) {
            (Ok(current), Some(Ok(installed))) => current == installed,
            _ => false,
        }
    }
}

impl Installer for SdkmanInstaller {
    fn needs_files(&self) -> bool {
        false
    }

    fn install(
        &self,
        entry: &CheckEntry,
        _: &[FetchedFile],
    ) -> Result<InstallOutcome, InstallError> {
        let (candidate, version) = entry
            .package
            .as_deref()
            .and_then(|package| package.split_once('/'))
            .ok_or_else(|| {
                InstallError::NotPossible(tr!("Package name unknown", "Paketname unbekannt"))
            })?;
        let answer = if self.is_default(candidate, entry.path.as_deref()) {
            "y"
        } else {
            "n"
        };
        let mut command = Command::new("/bin/bash");
        command
            .args(["-c", SCRIPT, "yaumm"])
            .arg(&self.directory)
            .args([candidate, version, answer])
            .env("SDKMAN_DIR", &self.directory);
        self.runner.run(&mut command)?;
        // SDKMAN does not always report failures through its exit code.
        let installed = self
            .directory
            .join("candidates")
            .join(candidate)
            .join(version);
        if installed.exists() {
            Ok(InstallOutcome::Installed { backup: None })
        } else {
            Err(InstallError::Command(format!(
                "sdk install {candidate} {version}"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::super::testing::{RecordingRunner, entry};
    use super::*;
    use crate::check::SourceKind;

    #[test]
    fn default_version_moves_along_only_if_it_was_updated() {
        let folder = TempDir::new().unwrap();
        let java = folder.path().join("candidates/java");
        for version in ["21.0.6-amzn", "25.0.2-amzn", "21.0.13-amzn", "25.0.5-amzn"] {
            fs::create_dir_all(java.join(version)).unwrap();
        }
        symlink("25.0.2-amzn", java.join("current")).unwrap();
        let runner = RecordingRunner::default();
        let installer = SdkmanInstaller::new(folder.path(), runner.clone());
        for (old, new) in [
            ("21.0.6-amzn", "21.0.13-amzn"),
            ("25.0.2-amzn", "25.0.5-amzn"),
        ] {
            let entry = CheckEntry {
                path: Some(java.join(old)),
                ..entry(SourceKind::Sdkman, &format!("java/{new}"))
            };
            installer.install(&entry, &[]).unwrap();
        }
        assert!(runner.0.borrow()[0].ends_with("java 21.0.13-amzn n"));
        assert!(runner.0.borrow()[1].ends_with("java 25.0.5-amzn y"));
    }

    #[test]
    fn missing_result_is_an_error() {
        let folder = TempDir::new().unwrap();
        let installer = SdkmanInstaller::new(folder.path(), RecordingRunner::default());
        let result = installer.install(&entry(SourceKind::Sdkman, "maven/9.9"), &[]);
        assert!(matches!(result, Err(InstallError::Command(_))));
    }
}

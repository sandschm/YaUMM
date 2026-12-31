//! Installs updates that have been downloaded and verified.

mod app_bundle;
mod backup;
mod handover;
mod homebrew;
mod replacement;
mod runner;
mod running;
mod sdkman;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::Command;

use thiserror::Error;

use crate::check::{CheckEntry, SourceKind};
use crate::fetch::FetchedFile;
use crate::tr;

pub use app_bundle::AppBundleInstaller;
pub use backup::{Backup, BackupStore};
pub use handover::{AppStoreHandover, ToolboxHandover};
pub use homebrew::{HomebrewInstaller, WindowedHomebrewInstaller};
pub use replacement::{AppReplacer, AppleInspector, BundleInspector};
pub use runner::{ForegroundRunner, LoggingRunner};
pub use running::{RunningApps, SystemRunningApps};
pub use sdkman::SdkmanInstaller;

#[derive(Debug, Error)]
pub enum InstallError {
    #[error("{}", tr!("{} is running", "{} läuft gerade", .0))]
    Running(String),
    #[error("{0}")]
    NotPossible(String),
    #[error("{}", tr!("{}. The previous version is unchanged", "{}. Die bisherige Version ist unverändert", .0))]
    Refused(String),
    #[error("{}", tr!("Another installation by YaUMM is still in progress", "Eine andere Installation von YaUMM läuft noch"))]
    Busy,
    #[error("{}", tr!("'{}' failed", "'{}' ist fehlgeschlagen", .0))]
    Command(String),
    #[error("{}", tr!("File access failed: {}", "Dateizugriff fehlgeschlagen: {}", .0))]
    Io(#[from] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed {
        /// Where the previous version is kept, if YaUMM replaced it itself.
        backup: Option<PathBuf>,
    },
    /// YaUMM replaced itself and still runs in the previous version.
    InstalledForNextStart,
    /// The update itself is in place, but a later step of the package manager
    /// failed.
    InstalledWithProblem { hint: String },
    /// The user has to finish the installation in another program.
    HandedOver { hint: String },
}

pub trait Installer {
    /// Whether the files have to be downloaded and verified before.
    fn needs_files(&self) -> bool;
    fn install(
        &self,
        entry: &CheckEntry,
        files: &[FetchedFile],
    ) -> Result<InstallOutcome, InstallError>;
}

/// Finds the right installer for each source.
#[derive(Default)]
pub struct UpdateInstaller {
    installers: HashMap<SourceKind, Box<dyn Installer>>,
}

impl UpdateInstaller {
    #[must_use]
    pub fn with(mut self, kind: SourceKind, installer: impl Installer + 'static) -> Self {
        self.installers.insert(kind, Box::new(installer));
        self
    }

    pub fn for_source(&self, kind: SourceKind) -> Option<&dyn Installer> {
        self.installers.get(&kind).map(Box::as_ref)
    }
}

/// Runs another program and waits for it.
pub trait ProgramRunner {
    fn run(&self, command: &mut Command) -> Result<(), InstallError>;
}

#[cfg(test)]
pub(crate) mod testing {
    use std::cell::RefCell;
    use std::process::Command;
    use std::rc::Rc;

    use super::{InstallError, ProgramRunner};
    use crate::check::{CheckEntry, SourceKind, UpdateStatus};

    /// Records command lines instead of running them.
    #[derive(Clone, Default)]
    pub struct RecordingRunner(pub Rc<RefCell<Vec<String>>>);

    impl ProgramRunner for RecordingRunner {
        fn run(&self, command: &mut Command) -> Result<(), InstallError> {
            let words: Vec<String> = std::iter::once(command.get_program())
                .chain(command.get_args())
                .map(|word| word.to_string_lossy().into_owned())
                .collect();
            self.0.borrow_mut().push(words.join(" "));
            Ok(())
        }
    }

    pub fn entry(source: SourceKind, package: &str) -> CheckEntry {
        CheckEntry {
            name: "Demo".to_owned(),
            source,
            package: Some(package.to_owned()),
            path: None,
            installed: Some("1.0".to_owned()),
            status: UpdateStatus::Outdated {
                latest: "2.0".to_owned(),
                major: false,
            },
        }
    }
}

//! Updates that only another program may install.

use std::process::Command;

use super::{InstallError, InstallOutcome, Installer, ProgramRunner};
use crate::check::CheckEntry;
use crate::fetch::FetchedFile;
use crate::tr;

const UPDATES_PAGE: &str = "macappstore://showUpdatesPage";
const TOOLBOX: &str = "com.jetbrains.toolbox";

pub(super) fn open() -> Command {
    Command::new("/usr/bin/open")
}

/// Opens the update page of the App Store.
pub struct AppStoreHandover(Box<dyn ProgramRunner>);

impl AppStoreHandover {
    pub fn new(runner: impl ProgramRunner + 'static) -> Self {
        Self(Box::new(runner))
    }
}

impl Installer for AppStoreHandover {
    fn needs_files(&self) -> bool {
        false
    }

    fn install(&self, _: &CheckEntry, _: &[FetchedFile]) -> Result<InstallOutcome, InstallError> {
        self.0.run(open().arg(UPDATES_PAGE))?;
        Ok(InstallOutcome::HandedOver {
            hint: tr!(
                "Please update in the App Store",
                "Bitte im App Store aktualisieren"
            ),
        })
    }
}

/// Opens JetBrains Toolbox, which keeps its own record of installed IDEs.
pub struct ToolboxHandover(Box<dyn ProgramRunner>);

impl ToolboxHandover {
    pub fn new(runner: impl ProgramRunner + 'static) -> Self {
        Self(Box::new(runner))
    }
}

impl Installer for ToolboxHandover {
    fn needs_files(&self) -> bool {
        false
    }

    fn install(&self, _: &CheckEntry, _: &[FetchedFile]) -> Result<InstallOutcome, InstallError> {
        self.0.run(open().args(["-b", TOOLBOX]))?;
        Ok(InstallOutcome::HandedOver {
            hint: tr!(
                "Please update in JetBrains Toolbox",
                "Bitte in JetBrains Toolbox aktualisieren"
            ),
        })
    }
}

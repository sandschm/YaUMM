//! Apps that belong to macOS itself.

use std::fs;

use crate::check::{AppSource, CheckError, Reason, SourceKind, UpdateStatus};
use crate::inventory::InstalledApp;

/// Safari appears in `/Applications` as a link into the system volume.
#[derive(Debug, Default)]
pub struct SystemSource;

impl AppSource for SystemSource {
    fn kind(&self) -> SourceKind {
        SourceKind::System
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        fs::canonicalize(&app.path).is_ok_and(|path| path.starts_with("/System"))
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        let status = UpdateStatus::unknown(Reason::UpdatedWithMacos);
        Ok(vec![status; apps.len()])
    }
}

//! The way of a single update, shared by command line and window.

use anyhow::{Context, bail};
use yaumm_core::check::CheckEntry;
use yaumm_core::download::Progress;
use yaumm_core::fetch::{FetchedFile, Trust};
use yaumm_core::install::{
    InstallError, InstallOutcome, RunningApps, SystemRunningApps, UpdateInstaller,
};
use yaumm_core::tr;

use crate::wiring::Fetcher;

/// Follows an update and answers questions on behalf of the user.
pub trait Observer {
    fn progress(&mut self, progress: Progress);
    fn fetched(&mut self, files: &[FetchedFile]);
    /// Whether a running app may be quit now.
    fn may_quit(&mut self, app: &str) -> anyhow::Result<bool>;
}

pub struct Processor {
    fetcher: Fetcher,
    installer: UpdateInstaller,
}

impl Processor {
    pub fn new(fetcher: Fetcher, installer: UpdateInstaller) -> Self {
        Self { fetcher, installer }
    }

    /// Loads and verifies an update without installing it.
    pub fn download(
        &self,
        entry: &CheckEntry,
        observer: &mut dyn Observer,
    ) -> anyhow::Result<Vec<FetchedFile>> {
        let files = self
            .fetcher
            .fetch(entry, &mut |progress| observer.progress(progress))?;
        observer.fetched(&files);
        if files.iter().any(|file| file.trust() == Trust::Rejected) {
            bail!(tr!(
                "The download was rejected",
                "Der Download wurde abgelehnt"
            ));
        }
        Ok(files)
    }

    pub fn install(
        &self,
        entry: &CheckEntry,
        observer: &mut dyn Observer,
    ) -> anyhow::Result<InstallOutcome> {
        let installer = self.installer.for_source(entry.source).with_context(|| {
            tr!(
                "This source has no installation",
                "Für diese Quelle gibt es keine Installation"
            )
        })?;
        let files = if installer.needs_files() {
            self.download(entry, observer)?
        } else {
            Vec::new()
        };
        let name = match installer.install(entry, &files) {
            Err(InstallError::Running(name)) => name,
            result => return Ok(result?),
        };
        let path = entry
            .path
            .as_deref()
            .with_context(|| tr!("Location unknown", "Speicherort unbekannt"))?;
        if !observer.may_quit(&name)? {
            bail!(tr!("{name} is still running", "{name} läuft noch"));
        }
        if !SystemRunningApps.quit(path)? {
            bail!(tr!(
                "{name} did not quit, maybe it asks about saving",
                "{name} hat sich nicht beendet, vielleicht fragt es nach dem Speichern"
            ));
        }
        Ok(installer.install(entry, &files)?)
    }
}

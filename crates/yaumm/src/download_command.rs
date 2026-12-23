//! The `download` and `folder` commands.

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use yaumm_core::check::CheckEntry;
use yaumm_core::download::Progress;
use yaumm_core::fetch::{FetchedFile, Trust};
use yaumm_core::signature::SignatureVerdict;
use yaumm_core::tr;

use crate::selection::{self, Selection};
use crate::wiring::{self, Environment, Fetcher};

const MEBIBYTE: u64 = 1024 * 1024;
const REFRESH_INTERVAL: Duration = Duration::from_millis(200);

pub fn run(selection: &Selection, directory: Option<PathBuf>) -> anyhow::Result<()> {
    let directory = directory.map_or_else(wiring::download_directory, |path| absolute(&path))?;
    let environment = Environment::load()?;
    let fetcher = environment.update_fetcher(directory.clone())?;
    let report = environment.check();
    for warning in &report.warnings {
        eprintln!("{}", tr!("Warning: {warning}", "Warnung: {warning}"));
    }
    let entries = if selection.all {
        let entries = selection::outdated(&report.entries, selection.major);
        let (available, skipped): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .partition(|entry| fetcher.supports(entry.source));
        if !skipped.is_empty() {
            println!(
                "{}",
                tr!(
                    "{} updates from the App Store and Homebrew formulae cannot be downloaded to \
                     the folder.",
                    "{} Updates aus App Store und Homebrew-Formeln lassen sich nicht in den \
                     Ordner laden.",
                    skipped.len()
                )
            );
        }
        available
    } else {
        selection::by_names(&report.entries, &selection.names)?
    };
    let entries = selection::without_duplicates(entries);
    println!(
        "{}",
        tr!(
            "{} downloads to {}",
            "{} Downloads nach {}",
            entries.len(),
            directory.display()
        )
    );
    download(&fetcher, &entries)
}

/// Continues after a failure, so that one broken server stops nothing else.
pub fn download(fetcher: &Fetcher, entries: &[&CheckEntry]) -> anyhow::Result<()> {
    let mut problems = 0;
    for entry in entries {
        println!("\n{}", entry.name);
        let mut display = ProgressDisplay::new();
        let result = fetcher.fetch(entry, &mut |progress| display.update(progress));
        display.finish();
        match result {
            Ok(files) => {
                for file in &files {
                    println!("  {}\n  {}", file.path.display(), describe(file));
                    problems += usize::from(file.trust() == Trust::Rejected);
                }
            }
            Err(error) => {
                println!("{}", tr!("  Error: {error}", "  Fehler: {error}"));
                problems += 1;
            }
        }
    }
    if problems > 0 {
        bail!(tr!(
            "{problems} of {} downloads with problems",
            "{problems} von {} Downloads mit Problemen",
            entries.len()
        ));
    }
    Ok(())
}

/// Shows or changes the download folder.
pub fn folder(directory: Option<PathBuf>) -> anyhow::Result<()> {
    if let Some(directory) = directory {
        let directory = absolute(&directory)?;
        if directory.exists() && !directory.is_dir() {
            bail!(tr!(
                "{} is not a folder",
                "{} ist kein Ordner",
                directory.display()
            ));
        }
        wiring::change_settings(|settings| settings.download_directory = Some(directory))?;
    }
    println!("{}", wiring::download_directory()?.display());
    Ok(())
}

pub fn absolute(path: &Path) -> anyhow::Result<PathBuf> {
    std::path::absolute(path).with_context(|| tr!("Invalid folder", "Ungültiger Ordner"))
}

pub fn describe(file: &FetchedFile) -> String {
    let checksum = if file.has_checksum {
        tr!("checksum matches", "Prüfsumme stimmt")
    } else {
        tr!("no checksum available", "keine Prüfsumme verfügbar")
    };
    let signature = match &file.signature {
        SignatureVerdict::Expected { team } => tr!(
            "publisher confirmed ({team})",
            "Hersteller bestätigt ({team})"
        ),
        SignatureVerdict::Signed { team } => tr!(
            "signed by {team}, no comparison possible",
            "signiert von {team}, kein Vergleich möglich"
        ),
        SignatureVerdict::NotComparable { reason } => tr!(
            "publisher cannot be checked: {reason}",
            "Hersteller nicht prüfbar: {reason}"
        ),
        SignatureVerdict::Rejected { reason } => reason.clone(),
    };
    let verdict = match file.trust() {
        Trust::Verified => tr!("Verified", "Geprüft"),
        Trust::Unverified => tr!("NOT VERIFIED", "UNGEPRÜFT"),
        Trust::Rejected => tr!(
            "REJECTED, please do not install",
            "ABGELEHNT, bitte nicht installieren"
        ),
    };
    format!("{verdict}: {checksum}, {signature}")
}

/// Shows progress in a terminal and stays silent in log files.
pub struct ProgressDisplay {
    is_active: bool,
    last: Option<Instant>,
}

impl ProgressDisplay {
    pub fn new() -> Self {
        Self {
            is_active: io::stderr().is_terminal(),
            last: None,
        }
    }

    pub fn update(&mut self, progress: Progress) {
        let is_recent = self
            .last
            .is_some_and(|last| last.elapsed() < REFRESH_INTERVAL);
        if !self.is_active || is_recent {
            return;
        }
        self.last = Some(Instant::now());
        let received = progress.received / MEBIBYTE;
        let text = match progress.total {
            Some(total) => tr!(
                "{received} of {} MB",
                "{received} von {} MB",
                total / MEBIBYTE
            ),
            None => format!("{received} MB"),
        };
        eprint!("\r  {text}   ");
        // A failed flush only delays the display.
        let _ = io::stderr().flush();
    }

    pub fn finish(&self) {
        if self.last.is_some() {
            eprint!("\r{:40}\r", "");
        }
    }
}

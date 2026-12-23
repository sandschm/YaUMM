//! The `install`, `backups` and `restore` commands.

use std::io::{self, IsTerminal, Write};
use std::path::Path;

use anyhow::{Context, bail};
use yaumm_core::check::{CheckEntry, UpdateStatus};
use yaumm_core::download::Progress;
use yaumm_core::fetch::FetchedFile;
use yaumm_core::install::{ForegroundRunner, InstallOutcome};
use yaumm_core::inventory;

use crate::download_command::{ProgressDisplay, describe};
use crate::processing::{Observer, Processor};
use crate::selection::{self, Selection};
use crate::wiring::{self, Environment};

pub fn install(selection: &Selection, yes: bool) -> anyhow::Result<()> {
    let environment = Environment::load()?;
    let report = environment.check();
    for warning in &report.warnings {
        eprintln!("Warnung: {warning}");
    }
    let candidates = if selection.all {
        selection::outdated(&report.entries, selection.major)
    } else {
        selection::by_names(&report.entries, &selection.names)?
    };
    let entries: Vec<&CheckEntry> = candidates
        .into_iter()
        .filter(|entry| announce(entry))
        .collect();
    if entries.is_empty() {
        println!("Es gibt nichts zu installieren.");
        return Ok(());
    }
    if !yes && !confirm(&format!("{} Updates installieren?", entries.len()))? {
        println!("Abgebrochen, es wurde nichts verändert.");
        return Ok(());
    }

    let processor = Processor::new(
        environment.update_fetcher(wiring::download_directory()?)?,
        environment.update_installer(ForegroundRunner, true)?,
    );
    let mut problems = 0;
    for entry in &entries {
        println!("\n{}", entry.name);
        let mut console = Console {
            may_ask: !yes,
            display: ProgressDisplay::new(),
        };
        match processor.install(entry, &mut console) {
            Ok(outcome) => print_outcome(entry, &outcome),
            Err(error) => {
                println!("  Nicht installiert: {error:#}");
                problems += 1;
            }
        }
    }
    if problems > 0 {
        bail!("{problems} von {} Updates nicht installiert", entries.len());
    }
    Ok(())
}

pub fn backups() -> anyhow::Result<()> {
    let store = wiring::backup_store()?;
    let backups = store.list();
    if backups.is_empty() {
        println!("Es sind keine alten Versionen aufgehoben.");
        return Ok(());
    }
    for backup in backups {
        println!(
            "{} {} | {}",
            backup.name(),
            backup.version().unwrap_or("-"),
            backup.original_path().display()
        );
    }
    println!("\nOrdner: {}", store.folder().display());
    Ok(())
}

pub fn restore(name: &str, yes: bool) -> anyhow::Result<()> {
    let backups = wiring::backup_store()?.list();
    let backup = backups
        .iter()
        .find(|backup| {
            backup.name().eq_ignore_ascii_case(name) || backup.original_path() == Path::new(name)
        })
        .with_context(|| format!("Von '{name}' ist keine alte Version aufgehoben"))?;
    let version = backup.version().unwrap_or("-");
    let question = format!("{} {version} zurückholen?", backup.name());
    if !yes && !confirm(&question)? {
        println!("Abgebrochen, es wurde nichts verändert.");
        return Ok(());
    }
    wiring::app_replacer()?.restore(backup)?;
    println!("{} {version} ist wieder installiert.", backup.name());
    Ok(())
}

/// Talks to the user through the terminal.
struct Console {
    may_ask: bool,
    display: ProgressDisplay,
}

impl Observer for Console {
    fn progress(&mut self, progress: Progress) {
        self.display.update(progress);
    }

    fn fetched(&mut self, files: &[FetchedFile]) {
        self.display.finish();
        for file in files {
            println!("  {}", describe(file));
        }
    }

    fn may_quit(&mut self, app: &str) -> anyhow::Result<bool> {
        if self.may_ask {
            confirm(&format!("  {app} läuft gerade. Jetzt beenden?"))
        } else {
            Ok(false)
        }
    }
}

/// Prints one line per app and reports whether there is something to install.
fn announce(entry: &CheckEntry) -> bool {
    let installed = entry.installed.as_deref().unwrap_or("-");
    let (text, is_update) = match &entry.status {
        UpdateStatus::Outdated { latest, major } => {
            let note = if *major { " (neue Hauptversion)" } else { "" };
            (format!("{installed} -> {latest}{note}"), true)
        }
        UpdateStatus::UpToDate => (format!("{installed} ist aktuell"), false),
        UpdateStatus::Discontinued => ("wird nicht mehr angeboten".to_owned(), false),
        UpdateStatus::Unknown { reason } => (reason.clone(), false),
    };
    println!("{} [{}]: {text}", entry.name, entry.source);
    is_update
}

fn print_outcome(entry: &CheckEntry, outcome: &InstallOutcome) {
    match outcome {
        InstallOutcome::Installed { backup } => {
            let version = entry
                .path
                .as_deref()
                .and_then(inventory::installed_version)
                .map(|version| format!(": {version}"))
                .unwrap_or_default();
            println!("  Installiert{version}");
            if backup.is_some() {
                println!("  Zurückholen mit: yaumm restore \"{}\"", entry.name);
            }
        }
        InstallOutcome::InstalledWithProblem { hint } => {
            println!("  Installiert. Hinweis: {hint}");
        }
        InstallOutcome::HandedOver { hint } => println!("  {hint}"),
    }
}

/// Anything but a clear yes means no.
fn confirm(question: &str) -> anyhow::Result<bool> {
    if !io::stdin().is_terminal() {
        bail!("Rückfrage ohne Terminal nicht möglich, siehe --yes");
    }
    print!("{question} [j/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(is_yes(&answer))
}

fn is_yes(answer: &str) -> bool {
    ["j", "ja", "y", "yes"].contains(&answer.trim().to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_yes_counts() {
        assert!(is_yes("J\n"));
        assert!(is_yes("ja"));
        for answer in ["", "\n", "n", "nein", "jein", "vielleicht"] {
            assert!(!is_yes(answer), "{answer}");
        }
    }
}

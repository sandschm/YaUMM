//! The `check` command.

use yaumm_core::check::{CheckEntry, Report, UpdateStatus};
use yaumm_core::tr;

use crate::wiring::Environment;

const NAME_WIDTH: usize = 36;
const VERSION_WIDTH: usize = 24;

pub fn run(all: bool, json: bool) -> anyhow::Result<()> {
    let report = Environment::load()?.check();
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_table(&report, all);
    }
    Ok(())
}

fn print_table(report: &Report, all: bool) {
    let visible = report
        .entries
        .iter()
        .filter(|entry| all || entry.status != UpdateStatus::UpToDate);
    let mut current_source = None;
    for entry in visible {
        if current_source != Some(entry.source) {
            println!("\n{}", entry.source);
            current_source = Some(entry.source);
        }
        println!(
            "  {} {} {}",
            cell(&entry.name, NAME_WIDTH),
            cell(entry.installed.as_deref().unwrap_or("-"), VERSION_WIDTH),
            describe(&entry.status)
        );
    }
    println!("\n{}", summary(&report.entries));
    for warning in &report.warnings {
        eprintln!("{}", tr!("Warning: {warning}", "Warnung: {warning}"));
    }
}

fn describe(status: &UpdateStatus) -> String {
    match status {
        UpdateStatus::UpToDate => tr!("up to date", "aktuell"),
        UpdateStatus::Outdated {
            latest,
            major: true,
        } => tr!(
            "-> {latest} (new major version)",
            "-> {latest} (neue Hauptversion)"
        ),
        UpdateStatus::Outdated { latest, .. } => format!("-> {latest}"),
        UpdateStatus::Discontinued => tr!("no longer offered", "wird nicht mehr angeboten"),
        UpdateStatus::Unknown { reason } => format!("? {reason}"),
    }
}

fn summary(entries: &[CheckEntry]) -> String {
    let count = |matches: fn(&UpdateStatus) -> bool| {
        entries
            .iter()
            .filter(|entry| matches(&entry.status))
            .count()
    };
    tr!(
        "{} checked: {} with an update, {} up to date, {} discontinued, {} unclear",
        "{} geprüft: {} mit Update, {} aktuell, {} eingestellt, {} unklar",
        entries.len(),
        count(|status| matches!(status, UpdateStatus::Outdated { .. })),
        count(|status| matches!(status, UpdateStatus::UpToDate)),
        count(|status| matches!(status, UpdateStatus::Discontinued)),
        count(|status| matches!(status, UpdateStatus::Unknown { .. })),
    )
}

/// Pads or shortens a text to exactly `width` characters.
fn cell(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        format!("{text:<width$}")
    } else {
        text.chars().take(width - 1).chain(['…']).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_have_a_fixed_width() {
        assert_eq!(cell("Dig®", 6), "Dig®  ");
        assert_eq!(cell("Indiana Jones", 6), "India…");
    }
}

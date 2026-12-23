//! Command line tools installed through Homebrew.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

use crate::check::{CheckEntry, CheckError, PackageSource, Reason, SourceKind, UpdateStatus};
use crate::version::Version;

#[derive(Debug)]
pub struct FormulaSource {
    brew: PathBuf,
}

impl FormulaSource {
    pub fn new(brew: impl Into<PathBuf>) -> Self {
        Self { brew: brew.into() }
    }

    fn run(&self, arguments: &[&str]) -> Result<String, CheckError> {
        let output = Command::new(&self.brew)
            .args(arguments)
            // A check must not update Homebrew itself.
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("HOMEBREW_NO_ANALYTICS", "1")
            .output()
            .map_err(|error| CheckError::Command(error.to_string()))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(CheckError::Command(message))
        }
    }
}

#[derive(Deserialize)]
struct Outdated {
    formulae: Vec<OutdatedFormula>,
}

#[derive(Deserialize)]
struct OutdatedFormula {
    name: String,
    current_version: String,
    pinned: bool,
}

impl PackageSource for FormulaSource {
    fn kind(&self) -> SourceKind {
        SourceKind::HomebrewFormula
    }

    fn check(&self) -> Result<Vec<CheckEntry>, CheckError> {
        let installed = self.run(&["list", "--formula", "--versions"])?;
        let outdated = self.run(&["outdated", "--formula", "--json=v2"])?;
        Ok(entries(&installed, serde_json::from_str(&outdated)?))
    }
}

/// `installed` has one line per formula: name, then all installed versions
/// with the newest one first.
fn entries(installed: &str, outdated: Outdated) -> Vec<CheckEntry> {
    let updates: HashMap<String, OutdatedFormula> = outdated
        .formulae
        .into_iter()
        .map(|formula| {
            // Formulae from third-party taps are reported as "user/tap/name".
            let name = formula.name.rsplit('/').next().unwrap_or(&formula.name);
            (name.to_owned(), formula)
        })
        .collect();
    installed
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            let version = words.next()?;
            let status = updates
                .get(name)
                .map_or(UpdateStatus::UpToDate, |update| status(version, update));
            Some(CheckEntry {
                name: name.to_owned(),
                source: SourceKind::HomebrewFormula,
                package: Some(name.to_owned()),
                path: None,
                installed: Some(version.to_owned()),
                status,
            })
        })
        .collect()
}

/// Homebrew decides what is outdated. Its answer is not second-guessed.
fn status(installed: &str, update: &OutdatedFormula) -> UpdateStatus {
    if update.pinned {
        let latest = &update.current_version;
        return UpdateStatus::unknown(Reason::PinnedInHomebrew {
            latest: latest.clone(),
        });
    }
    let major = |text| Version::parse(text).map(|version| version.major());
    UpdateStatus::Outdated {
        latest: update.current_version.clone(),
        major: major(installed) != major(&update.current_version),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_homebrew_are_combined() {
        let installed = "gh 2.100.0\nopenssl@3 3.6.4 3.6.3\nxz 5.8.5\nnode 26.8.2\n";
        let outdated = r#"{"formulae":[
            {"name":"gh","installed_versions":["2.100.0"],"current_version":"2.108.0","pinned":false,"pinned_version":null},
            {"name":"user/tap/node","installed_versions":["26.8.2"],"current_version":"27.0.0","pinned":false,"pinned_version":null},
            {"name":"openssl@3","installed_versions":["3.6.4"],"current_version":"3.7.0","pinned":true,"pinned_version":"3.6.4"}],"casks":[]}"#;
        let entries = entries(installed, serde_json::from_str(outdated).unwrap());
        let statuses: Vec<_> = entries.into_iter().map(|entry| entry.status).collect();
        let outdated = |latest: &str, major| UpdateStatus::Outdated {
            latest: latest.to_owned(),
            major,
        };
        assert_eq!(statuses[0], outdated("2.108.0", false));
        assert!(matches!(statuses[1], UpdateStatus::Unknown { .. }));
        assert_eq!(statuses[2], UpdateStatus::UpToDate);
        assert_eq!(statuses[3], outdated("27.0.0", true));
    }
}

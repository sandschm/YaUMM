//! Finds the updates that the user asked for.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, bail};
use yaumm_core::check::{CheckEntry, UpdateStatus};
use yaumm_core::tr;

/// Which updates the user asked for.
pub struct Selection {
    pub names: Vec<String>,
    pub all: bool,
    pub major: bool,
}

pub fn outdated(entries: &[CheckEntry], with_major: bool) -> Vec<&CheckEntry> {
    entries
        .iter()
        .filter(|entry| match entry.status {
            UpdateStatus::Outdated { major, .. } => with_major || !major,
            _ => false,
        })
        .collect()
}

/// Accepts full paths, exact names and parts of a name, in this order. An app
/// that is installed twice is returned twice.
pub fn by_names<'a>(
    entries: &'a [CheckEntry],
    names: &[String],
) -> anyhow::Result<Vec<&'a CheckEntry>> {
    let mut selected = Vec::new();
    for name in names {
        let wanted = name.to_lowercase();
        let matching = |matches: &dyn Fn(&str) -> bool| -> Vec<&CheckEntry> {
            entries
                .iter()
                .filter(|entry| {
                    matches(&entry.name.to_lowercase())
                        || entry.package.as_deref().is_some_and(matches)
                })
                .collect()
        };
        let path = Path::new(name);
        if path.is_absolute() {
            let entry = entries
                .iter()
                .find(|entry| entry.path.as_deref() == Some(path))
                .with_context(|| {
                    tr!("{name} is not a known app", "{name} ist keine bekannte App")
                })?;
            selected.push(entry);
            continue;
        }
        let mut found = matching(&|candidate| candidate == wanted);
        if found.is_empty() {
            found = matching(&|candidate| candidate.contains(&wanted));
            let different = without_duplicates(found.clone());
            if different.len() > 1 {
                let names: Vec<&str> = different.iter().map(|entry| entry.name.as_str()).collect();
                bail!(tr!(
                    "'{name}' is ambiguous: {}",
                    "'{name}' ist nicht eindeutig: {}",
                    names.join(", ")
                ));
            }
        }
        if found.is_empty() {
            bail!(tr!(
                "'{name}' is not installed",
                "'{name}' ist nicht installiert"
            ));
        }
        selected.extend(found);
    }
    Ok(selected)
}

/// The same app can be installed twice, e.g. in both application folders.
pub fn without_duplicates(entries: Vec<&CheckEntry>) -> Vec<&CheckEntry> {
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|entry| match &entry.package {
            Some(package) => seen.insert((entry.source, package)),
            None => true,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use yaumm_core::check::SourceKind;

    use super::*;

    fn entry(name: &str, package: &str, major: Option<bool>) -> CheckEntry {
        CheckEntry {
            name: name.to_owned(),
            source: SourceKind::Catalog,
            package: Some(package.to_owned()),
            path: None,
            installed: None,
            status: major.map_or(UpdateStatus::UpToDate, |major| UpdateStatus::Outdated {
                latest: "2".to_owned(),
                major,
            }),
        }
    }

    fn sample() -> Vec<CheckEntry> {
        let mut entries = vec![
            entry("Parallels Desktop", "parallels", Some(false)),
            entry("Parallels Toolbox", "parallels-toolbox", None),
            entry("DaisyDisk", "daisydisk", Some(true)),
            entry("DaisyDisk", "daisydisk", Some(true)),
        ];
        entries[3].path = Some(PathBuf::from("/Applications/B.app"));
        entries
    }

    #[test]
    fn every_copy_of_an_app_is_found() {
        let entries = sample();
        for name in ["daisydisk", "daisy"] {
            assert_eq!(by_names(&entries, &[name.to_owned()]).unwrap().len(), 2);
        }
    }

    fn selected(names: &[&str]) -> anyhow::Result<Vec<String>> {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let entries = sample();
        let found = without_duplicates(by_names(&entries, &names)?);
        Ok(found.iter().map(|entry| entry.name.clone()).collect())
    }

    #[test]
    fn names_are_found_without_guessing() {
        assert_eq!(selected(&["daisydisk"]).unwrap(), ["DaisyDisk"]);
        assert_eq!(selected(&["daisy"]).unwrap(), ["DaisyDisk"]);
        assert_eq!(selected(&["parallels"]).unwrap(), ["Parallels Desktop"]);
        assert_eq!(selected(&["/Applications/B.app"]).unwrap(), ["DaisyDisk"]);
        assert!(selected(&["/Applications/C.app"]).is_err());
        assert!(selected(&["paral"]).is_err());
        assert!(selected(&["unknown"]).is_err());
    }

    #[test]
    fn major_upgrades_have_to_be_requested() {
        assert_eq!(outdated(&sample(), false).len(), 1);
        assert_eq!(outdated(&sample(), true).len(), 3);
    }
}

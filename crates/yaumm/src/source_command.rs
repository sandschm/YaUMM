//! The `source` command.

use anyhow::bail;
use yaumm_core::check::CheckEntry;
use yaumm_core::custom::CustomSource;
use yaumm_core::tr;

use crate::selection;
use crate::wiring::{self, Environment};

pub fn list() -> anyhow::Result<()> {
    let sources = wiring::custom_sources()?;
    if sources.iter().next().is_none() {
        println!(
            "{}",
            tr!(
                "You have not assigned any sources.",
                "Du hast keine Quellen zugewiesen."
            )
        );
    }
    for (bundle_id, source) in sources.iter() {
        println!("{bundle_id}: {source}");
    }
    Ok(())
}

pub fn set(name: String, source: &str) -> anyhow::Result<()> {
    // Checked first, because looking for the app takes a while.
    let source: CustomSource = source.parse()?;
    let entry = find(name)?;
    let release = wiring::assign_source(&entry, source.clone())?;
    println!(
        "{}",
        tr!(
            "{} now gets its updates from {source}. Newest version there: {}, installed: {}",
            "{} bekommt Updates jetzt von {source}. Neueste Version dort: {}, installiert: {}",
            entry.name,
            release.version,
            entry.installed.as_deref().unwrap_or("-")
        )
    );
    if let Err(problem) = release.package {
        println!("{}", tr!("Note: {problem}", "Hinweis: {problem}"));
    }
    Ok(())
}

pub fn remove(name: String) -> anyhow::Result<()> {
    let entry = find(name)?;
    if !wiring::remove_source(&entry)? {
        bail!(tr!(
            "You have not assigned a source to {}",
            "Du hast {} keine Quelle zugewiesen",
            entry.name
        ));
    }
    println!(
        "{}",
        tr!(
            "The source of {} was removed.",
            "Die Quelle von {} wurde entfernt.",
            entry.name
        )
    );
    Ok(())
}

/// Copies of an app share their source, so any of them will do. A package of
/// the same name, e.g. from Homebrew, is not meant.
fn find(name: String) -> anyhow::Result<CheckEntry> {
    let report = Environment::load()?.check();
    let found = selection::by_names(&report.entries, &[name])?;
    Ok(preferred(&found).clone())
}

fn preferred<'a>(found: &[&'a CheckEntry]) -> &'a CheckEntry {
    found
        .iter()
        .find(|entry| entry.source.is_replaceable() && entry.path.is_some())
        .unwrap_or(&found[0])
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use yaumm_core::check::{Reason, SourceKind, UpdateStatus};

    use super::*;

    #[test]
    fn the_app_is_meant_and_not_the_package_of_the_same_name() {
        let package = CheckEntry {
            name: "fuse-t".to_owned(),
            source: SourceKind::Homebrew,
            package: Some("fuse-t".to_owned()),
            path: None,
            installed: None,
            status: UpdateStatus::unknown(Reason::NoSource),
        };
        let app = CheckEntry {
            source: SourceKind::None,
            path: Some(PathBuf::from("/Applications/fuse-t.app")),
            ..package.clone()
        };
        assert_eq!(preferred(&[&package, &app]), &app);
        assert_eq!(preferred(&[&package]), &package);
    }
}

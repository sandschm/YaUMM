//! Assigns installed software to update sources and collects their answers.

use std::fmt;
use std::path::PathBuf;
use std::thread;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::http::HttpError;
use crate::inventory::InstalledApp;
use crate::tr;
use crate::version::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    AppStore,
    Homebrew,
    HomebrewFormula,
    JetBrainsToolbox,
    Gog,
    Microsoft,
    Catalog,
    /// Assigned by the user.
    Custom,
    Sdkman,
    System,
    None,
}

impl SourceKind {
    /// Whether the user can assign another source. All others belong to a
    /// program that would not notice when YaUMM replaces the app.
    pub const fn is_replaceable(self) -> bool {
        matches!(self, Self::Catalog | Self::Custom | Self::None)
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::AppStore => "App Store".to_owned(),
            Self::Homebrew => "Homebrew".to_owned(),
            Self::HomebrewFormula => "Homebrew-Formel".to_owned(),
            Self::JetBrainsToolbox => "JetBrains Toolbox".to_owned(),
            Self::Gog => "GOG".to_owned(),
            Self::Microsoft => "Microsoft".to_owned(),
            Self::Catalog => "Katalog".to_owned(),
            Self::Custom => tr!("Own sources", "Eigene Quellen"),
            Self::Sdkman => "SDKMAN".to_owned(),
            Self::System => "macOS".to_owned(),
            Self::None => tr!("No source", "Ohne Quelle"),
        };
        formatter.pad(&text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum UpdateStatus {
    UpToDate,
    Outdated {
        latest: String,
        major: bool,
    },
    /// The publisher no longer offers updates through this source.
    Discontinued,
    Unknown {
        reason: Reason,
    },
}

/// Why nothing can be said about updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    NoSource,
    SourceUnreachable,
    NotInCatalog,
    RemovedFromCatalog,
    IncomparableVersion,
    NotInAppStore,
    UpdatedWithMacos,
    GogGameUnreadable,
    GogGameWithoutBuild,
    GogWithoutMacBuild,
    PinnedInHomebrew {
        latest: String,
    },
    UpdatedWithMicrosoft365,
    GpgSuiteCountsDifferently,
    UpdatesItself,
    NoRelease,
    NoPackageForThisMac,
    /// Asked for by its number, without a check.
    RequestedDirectly,
}

impl fmt::Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::NoSource => tr!("No update source known", "Keine Update-Quelle bekannt"),
            Self::SourceUnreachable => tr!("Source not reachable", "Quelle nicht erreichbar"),
            Self::NotInCatalog => tr!("Not in the Homebrew catalog", "Nicht im Homebrew-Katalog"),
            Self::RemovedFromCatalog => tr!(
                "No longer in the Homebrew catalog",
                "Nicht mehr im Homebrew-Katalog"
            ),
            Self::IncomparableVersion => {
                tr!("Version cannot be compared", "Version nicht vergleichbar")
            }
            Self::NotInAppStore => tr!(
                "No longer found in the App Store",
                "Im App Store nicht mehr zu finden"
            ),
            Self::UpdatedWithMacos => {
                tr!("Updated together with macOS", "Wird mit macOS aktualisiert")
            }
            Self::GogGameUnreadable => tr!("Game data not readable", "Spieldaten nicht lesbar"),
            Self::GogGameWithoutBuild => tr!(
                "The game has no build number",
                "Spiel nennt keine Build-Nummer"
            ),
            Self::GogWithoutMacBuild => tr!(
                "GOG lists no build for macOS",
                "GOG nennt keinen Build für macOS"
            ),
            Self::PinnedInHomebrew { latest } => tr!(
                "Pinned in Homebrew, latest is {latest}",
                "In Homebrew angeheftet, neu wäre {latest}"
            ),
            Self::UpdatedWithMicrosoft365 => tr!(
                "Part of Microsoft 365, updated there",
                "Bestandteil von Microsoft 365, wird dort mit aktualisiert"
            ),
            Self::GpgSuiteCountsDifferently => tr!(
                "GPG Suite counts differently than the app",
                "GPG Suite zählt anders als die App"
            ),
            Self::UpdatesItself => tr!(
                "Updates itself when it starts",
                "Aktualisiert sich beim Start selbst"
            ),
            Self::NoRelease => tr!(
                "No suitable release at the own source",
                "Keine passende Version bei der eigenen Quelle"
            ),
            Self::NoPackageForThisMac => tr!(
                "The newest release has no package for this Mac",
                "Die neueste Version enthält kein Paket für diesen Mac"
            ),
            Self::RequestedDirectly => tr!("Requested directly", "Direkt angefordert"),
        };
        formatter.write_str(&text)
    }
}

impl UpdateStatus {
    pub const fn unknown(reason: Reason) -> Self {
        Self::Unknown { reason }
    }

    /// Compares two version texts.
    pub fn compare(installed: Option<&str>, build: Option<&str>, latest: &str) -> Self {
        let parsed = installed.and_then(Version::parse);
        let (Some(installed), Some(newest)) = (parsed, Version::parse(latest)) else {
            return Self::unknown(Reason::IncomparableVersion);
        };
        let build = build.and_then(Version::parse);
        Self::from_versions(&installed, build.as_ref(), &newest, latest)
    }

    pub(crate) fn from_versions(
        installed: &Version,
        build: Option<&Version>,
        newest: &Version,
        latest: &str,
    ) -> Self {
        if installed.is_outdated(build, newest) {
            Self::Outdated {
                latest: latest.split(',').next().unwrap_or(latest).to_owned(),
                major: installed.major() != newest.major(),
            }
        } else {
            Self::UpToDate
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckEntry {
    pub name: String,
    pub source: SourceKind,
    /// How the source itself calls the update, e.g. the token of a cask.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Where the software is installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    pub installed: Option<String>,
    pub status: UpdateStatus,
}

impl CheckEntry {
    pub fn for_app(app: &InstalledApp, source: SourceKind, status: UpdateStatus) -> Self {
        Self {
            name: app.name.clone(),
            source,
            package: None,
            path: Some(app.path.clone()),
            installed: app.display_version().map(str::to_owned),
            status,
        }
    }
}

#[derive(Debug, Error)]
pub enum CheckError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("{}", tr!("Unexpected answer: {}", "Unerwartete Antwort: {}", .0))]
    InvalidResponse(#[from] serde_json::Error),
    #[error("{0}")]
    Command(String),
}

/// An update source for app bundles.
pub trait AppSource: Send + Sync {
    fn kind(&self) -> SourceKind;
    /// Whether this source is responsible for the app.
    fn claims(&self, app: &InstalledApp) -> bool;
    /// How the source calls this app, if a download needs to know.
    fn package(&self, _app: &InstalledApp) -> Option<String> {
        None
    }
    /// Returns one status per app, in the same order.
    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError>;
}

/// An update source for software that is not an app bundle.
pub trait PackageSource: Send + Sync {
    fn kind(&self) -> SourceKind;
    fn check(&self) -> Result<Vec<CheckEntry>, CheckError>;
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub entries: Vec<CheckEntry>,
    pub warnings: Vec<String>,
}

/// Asks every source and never lets one failing source hide the others.
#[derive(Default)]
pub struct UpdateChecker {
    app_sources: Vec<Box<dyn AppSource>>,
    package_sources: Vec<Box<dyn PackageSource>>,
}

impl UpdateChecker {
    /// Adds a source. The first one that claims an app is responsible for it.
    #[must_use]
    pub fn with_apps(mut self, source: impl AppSource + 'static) -> Self {
        self.app_sources.push(Box::new(source));
        self
    }

    #[must_use]
    pub fn with_packages(mut self, source: impl PackageSource + 'static) -> Self {
        self.package_sources.push(Box::new(source));
        self
    }

    pub fn run(&self, apps: &[InstalledApp]) -> Report {
        let (groups, orphans) = self.assign(apps);
        let mut report = Report {
            entries: orphans
                .into_iter()
                .map(|app| {
                    let status = UpdateStatus::unknown(Reason::NoSource);
                    CheckEntry::for_app(app, SourceKind::None, status)
                })
                .collect(),
            warnings: Vec::new(),
        };
        thread::scope(|scope| {
            let app_checks: Vec<_> = self
                .app_sources
                .iter()
                .zip(groups)
                .filter(|(_, group)| !group.is_empty())
                .map(|(source, group)| scope.spawn(move || check_apps(source.as_ref(), &group)))
                .collect();
            let package_checks: Vec<_> = self
                .package_sources
                .iter()
                .map(|source| scope.spawn(move || check_packages(source.as_ref())))
                .collect();
            for check in app_checks.into_iter().chain(package_checks) {
                match check.join() {
                    Ok((entries, warning)) => {
                        report.entries.extend(entries);
                        report.warnings.extend(warning);
                    }
                    Err(_) => report.warnings.push(tr!(
                        "One source stopped unexpectedly",
                        "Eine Quelle ist unerwartet abgebrochen"
                    )),
                }
            }
        });
        report
            .entries
            .sort_by_cached_key(|entry| (entry.source, entry.name.to_lowercase()));
        report
    }

    fn assign<'a>(
        &self,
        apps: &'a [InstalledApp],
    ) -> (Vec<Vec<&'a InstalledApp>>, Vec<&'a InstalledApp>) {
        let mut groups = vec![Vec::new(); self.app_sources.len()];
        let mut orphans = Vec::new();
        for app in apps {
            match self
                .app_sources
                .iter()
                .position(|source| source.claims(app))
            {
                Some(index) => groups[index].push(app),
                None => orphans.push(app),
            }
        }
        (groups, orphans)
    }
}

type SourceResult = (Vec<CheckEntry>, Option<String>);

fn check_apps(source: &dyn AppSource, apps: &[&InstalledApp]) -> SourceResult {
    let kind = source.kind();
    let (statuses, warning) = match source.check(apps) {
        Ok(statuses) => (statuses, None),
        Err(error) => (Vec::new(), Some(format!("{kind}: {error}"))),
    };
    let missing = || UpdateStatus::unknown(Reason::SourceUnreachable);
    let entries = apps
        .iter()
        .zip(statuses.into_iter().chain(std::iter::repeat_with(missing)))
        .map(|(app, status)| CheckEntry {
            package: source.package(app),
            ..CheckEntry::for_app(app, kind, status)
        })
        .collect();
    (entries, warning)
}

fn check_packages(source: &dyn PackageSource) -> SourceResult {
    match source.check() {
        Ok(entries) => (entries, None),
        Err(error) => (Vec::new(), Some(format!("{}: {error}", source.kind()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeSource {
        kind: SourceKind,
        prefix: &'static str,
        works: bool,
    }

    impl AppSource for FakeSource {
        fn kind(&self) -> SourceKind {
            self.kind
        }
        fn claims(&self, app: &InstalledApp) -> bool {
            app.name.starts_with(self.prefix)
        }
        fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
            if self.works {
                Ok(vec![UpdateStatus::UpToDate; apps.len()])
            } else {
                Err(CheckError::Command("kaputt".to_owned()))
            }
        }
    }

    fn app(name: &str) -> InstalledApp {
        InstalledApp {
            path: PathBuf::from(format!("/Applications/{name}.app")),
            name: name.to_owned(),
            bundle_id: String::new(),
            version: Some("1.0".to_owned()),
            build: None,
        }
    }

    fn fake(kind: SourceKind, prefix: &'static str, works: bool) -> FakeSource {
        FakeSource {
            kind,
            prefix,
            works,
        }
    }

    #[test]
    fn first_responsible_source_wins_and_no_app_is_lost() {
        let checker = UpdateChecker::default()
            .with_apps(fake(SourceKind::AppStore, "ab", true))
            .with_apps(fake(SourceKind::Catalog, "a", true));
        let report = checker.run(&[app("abc"), app("axx"), app("zzz")]);
        let sources: Vec<_> = report
            .entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.source))
            .collect();
        assert_eq!(
            sources,
            [
                ("abc", SourceKind::AppStore),
                ("axx", SourceKind::Catalog),
                ("zzz", SourceKind::None)
            ]
        );
    }

    #[test]
    fn failing_source_is_reported_without_losing_its_apps() {
        let checker = UpdateChecker::default()
            .with_apps(fake(SourceKind::AppStore, "a", false))
            .with_apps(fake(SourceKind::Catalog, "b", true));
        let report = checker.run(&[app("a"), app("b")]);
        assert_eq!(report.warnings, ["App Store: kaputt"]);
        assert!(matches!(
            report.entries[0].status,
            UpdateStatus::Unknown { .. }
        ));
        assert_eq!(report.entries[1].status, UpdateStatus::UpToDate);
    }

    #[test]
    fn major_upgrades_are_marked() {
        let status = UpdateStatus::compare(Some("6.6"), None, "7.0,123");
        let expected = UpdateStatus::Outdated {
            latest: "7.0".to_owned(),
            major: true,
        };
        assert_eq!(status, expected);
    }
}

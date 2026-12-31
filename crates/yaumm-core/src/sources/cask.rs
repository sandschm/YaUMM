//! Everything that is compared with the Homebrew cask catalog.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::catalog::{Cask, Catalog};
use crate::check::{
    AppSource, CheckEntry, CheckError, PackageSource, Reason, SourceKind, UpdateStatus,
};
use crate::inventory::InstalledApp;
use crate::mapping::{Mapping, Rule};
use crate::version::Version;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// One sentence in English.
    pub summary: Option<String>,
    /// A web address, never anything else that could be opened.
    pub homepage: Option<String>,
}

/// Finds the catalog entry of an app and compares versions with it.
#[derive(Debug)]
pub struct CaskResolver {
    catalog: Catalog,
    mapping: Mapping,
}

impl CaskResolver {
    pub fn new(catalog: Catalog, mapping: Mapping) -> Self {
        Self { catalog, mapping }
    }

    fn rule(&self, app: &InstalledApp) -> Option<&Rule> {
        self.mapping.rule(&app.bundle_id)
    }

    pub(super) fn cask(&self, app: &InstalledApp) -> Option<&Cask> {
        match self.rule(app).and_then(|rule| rule.cask.as_deref()) {
            Some(token) => self.catalog.by_token(token),
            None => self
                .catalog
                .by_app_name(&app.file_name())
                .or_else(|| self.catalog.by_bundle_id(&app.bundle_id)),
        }
    }

    /// What the catalog says about the software behind an entry.
    pub fn description(&self, entry: &CheckEntry) -> Option<Description> {
        let cask = self.cask_of(entry)?;
        Some(Description {
            summary: cask.desc.clone(),
            homepage: cask.homepage.clone().filter(|address| {
                address.starts_with("https://") || address.starts_with("http://")
            }),
        })
    }

    pub(crate) fn download_address(&self, entry: &CheckEntry) -> Option<&str> {
        self.cask_of(entry)?.url.as_deref()
    }

    fn cask_of(&self, entry: &CheckEntry) -> Option<&Cask> {
        // Other sources use names that can mean something else in the catalog.
        let is_cask = matches!(
            entry.source,
            SourceKind::Catalog
                | SourceKind::Homebrew
                | SourceKind::Microsoft
                | SourceKind::JetBrainsToolbox
        );
        let token = entry.package.as_deref().filter(|_| is_cask)?;
        self.catalog.by_token(token)
    }

    pub(crate) fn by_token(&self, token: &str) -> Option<&Cask> {
        self.catalog.by_token(token)
    }

    /// Compares `app` with its own catalog entry.
    pub(super) fn status(&self, app: &InstalledApp) -> UpdateStatus {
        self.status_with(app, self.cask(app))
    }

    fn status_with(&self, app: &InstalledApp, cask: Option<&Cask>) -> UpdateStatus {
        let default_rule = Rule::default();
        let rule = self.rule(app).unwrap_or(&default_rule);
        if let Some(reason) = &rule.incomparable {
            return UpdateStatus::unknown(reason.clone());
        }
        let Some(cask) = cask else {
            return UpdateStatus::unknown(Reason::NotInCatalog);
        };
        if cask.disabled {
            return UpdateStatus::Discontinued;
        }
        let installed = app.display_version().and_then(Version::parse);
        let (Some(installed), Some(latest)) = (installed, Version::parse(&cask.version)) else {
            return UpdateStatus::unknown(Reason::IncomparableVersion);
        };
        let installed = installed.without_leading(rule.skip_installed_components);
        let latest = match rule.compare_components {
            Some(count) => latest.truncated(count),
            None => latest,
        };
        let build = app.build.as_deref().and_then(Version::parse);
        UpdateStatus::from_versions(&installed, build.as_ref(), &latest, &cask.version)
    }
}

/// Apps that were installed by hand but are known to the catalog.
#[derive(Debug)]
pub struct CatalogSource(Arc<CaskResolver>);

impl CatalogSource {
    pub fn new(resolver: Arc<CaskResolver>) -> Self {
        Self(resolver)
    }
}

impl AppSource for CatalogSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Catalog
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        self.0.cask(app).is_some()
    }

    fn package(&self, app: &InstalledApp) -> Option<String> {
        self.0.cask(app).map(|cask| cask.token.clone())
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        Ok(apps.iter().map(|app| self.0.status(app)).collect())
    }
}

/// Apps that Microsoft AutoUpdate maintains. Its own command line tool is
/// not used here, because even listing updates may start an installation.
#[derive(Debug)]
pub struct MicrosoftSource(Arc<CaskResolver>);

impl MicrosoftSource {
    pub fn new(resolver: Arc<CaskResolver>) -> Self {
        Self(resolver)
    }
}

impl AppSource for MicrosoftSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Microsoft
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        self.0.rule(app).is_some_and(|rule| rule.microsoft)
    }

    fn package(&self, app: &InstalledApp) -> Option<String> {
        self.0.cask(app).map(|cask| cask.token.clone())
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        Ok(apps.iter().map(|app| self.0.status(app)).collect())
    }
}

/// One cask installed by Homebrew.
#[derive(Debug, PartialEq, Eq)]
struct InstalledCask {
    token: String,
    version: String,
    apps: Vec<PathBuf>,
}

/// Reads `Caskroom/<token>/<version>/`, where apps are links to their target.
fn read_caskroom(caskroom: &Path) -> Vec<InstalledCask> {
    let visible_entries = |folder: &Path| -> Vec<PathBuf> {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| !file_name(path).starts_with('.'))
            .collect()
    };
    visible_entries(caskroom)
        .iter()
        .filter_map(|folder| {
            let newest = visible_entries(folder)
                .into_iter()
                .max_by_key(|path| fs::metadata(path).and_then(|data| data.modified()).ok())?;
            Some(InstalledCask {
                token: file_name(folder),
                version: file_name(&newest),
                apps: visible_entries(&newest)
                    .iter()
                    .filter_map(|path| fs::read_link(path).ok())
                    .collect(),
            })
        })
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Apps installed through Homebrew. Their version is read from the app, since
/// Homebrew does not notice when an app updates itself.
#[derive(Debug)]
pub struct CaskroomApps {
    resolver: Arc<CaskResolver>,
    tokens: HashMap<PathBuf, String>,
}

impl CaskroomApps {
    pub fn new(resolver: Arc<CaskResolver>, caskroom: &Path) -> Self {
        let tokens = read_caskroom(caskroom)
            .into_iter()
            .flat_map(|cask| {
                let token = cask.token;
                cask.apps.into_iter().map(move |path| (path, token.clone()))
            })
            .collect();
        Self { resolver, tokens }
    }
}

impl AppSource for CaskroomApps {
    fn kind(&self) -> SourceKind {
        SourceKind::Homebrew
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        self.tokens.contains_key(&app.path)
    }

    fn package(&self, app: &InstalledApp) -> Option<String> {
        self.tokens.get(&app.path).cloned()
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        let status = |app: &&InstalledApp| {
            let cask = self
                .tokens
                .get(&app.path)
                .and_then(|token| self.resolver.catalog.by_token(token));
            self.resolver.status_with(app, cask)
        };
        Ok(apps.iter().map(status).collect())
    }
}

/// Casks without an app, such as drivers and command line tools.
#[derive(Debug)]
pub struct CaskroomPackages {
    resolver: Arc<CaskResolver>,
    caskroom: PathBuf,
}

impl CaskroomPackages {
    pub fn new(resolver: Arc<CaskResolver>, caskroom: impl Into<PathBuf>) -> Self {
        Self {
            resolver,
            caskroom: caskroom.into(),
        }
    }

    fn status(&self, installed: &InstalledCask) -> UpdateStatus {
        let Some(cask) = self.resolver.catalog.by_token(&installed.token) else {
            return UpdateStatus::unknown(Reason::RemovedFromCatalog);
        };
        if cask.disabled {
            return UpdateStatus::Discontinued;
        }
        if cask.version == installed.version {
            return UpdateStatus::UpToDate;
        }
        // Homebrew's own record is exact, so any difference is an update.
        let major = |text| Version::parse(text).map(|version| version.major());
        UpdateStatus::Outdated {
            latest: cask.version.clone(),
            major: major(&cask.version) != major(&installed.version),
        }
    }
}

impl PackageSource for CaskroomPackages {
    fn kind(&self) -> SourceKind {
        SourceKind::Homebrew
    }

    fn check(&self) -> Result<Vec<CheckEntry>, CheckError> {
        let entries = read_caskroom(&self.caskroom)
            .into_iter()
            .filter(|cask| cask.apps.is_empty())
            .map(|cask| CheckEntry {
                status: self.status(&cask),
                package: Some(cask.token.clone()),
                name: cask.token,
                source: SourceKind::Homebrew,
                path: None,
                installed: Some(cask.version),
            })
            .collect();
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;
    use crate::catalog::tests::SAMPLE;
    use crate::sources::testing::app;

    fn resolver() -> Arc<CaskResolver> {
        Arc::new(CaskResolver::new(
            Catalog::parse(SAMPLE, "arm64_tahoe").unwrap(),
            Mapping::built_in().unwrap(),
        ))
    }

    fn status(app: &InstalledApp) -> UpdateStatus {
        resolver().status(app)
    }

    #[test]
    fn special_version_formats_are_understood() {
        let brave = |version| app("Brave Browser.app", "com.brave.Browser", version, "201.68");
        assert_eq!(status(&brave("159.1.101.68")), UpdateStatus::UpToDate);
        assert!(matches!(
            status(&brave("158.1.100.12")),
            UpdateStatus::Outdated { major: false, .. }
        ));
        let word = app(
            "Microsoft Word.app",
            "com.microsoft.Word",
            "16.118",
            "16.118.26121439",
        );
        assert_eq!(status(&word), UpdateStatus::UpToDate);
    }

    #[test]
    fn only_entries_from_the_catalog_are_described() {
        let json = r#"[
            {"token": "gh", "version": "1", "desc": "Demo", "homepage": "file:///etc"},
            {"token": "vlc", "version": "3", "desc": "Player", "homepage": "https://vlc.example"}
        ]"#;
        let catalog = Catalog::parse(json, "arm64_tahoe").unwrap();
        let resolver = CaskResolver::new(catalog, Mapping::built_in().unwrap());
        let describe = |package: &str, source| {
            let vlc = app("VLC.app", "org.videolan.vlc", "3", "");
            let mut entry = CheckEntry::for_app(&vlc, source, UpdateStatus::UpToDate);
            entry.package = Some(package.to_owned());
            resolver.description(&entry)
        };
        let vlc = describe("vlc", SourceKind::Catalog).unwrap();
        assert_eq!(vlc.summary.as_deref(), Some("Player"));
        assert_eq!(vlc.homepage.as_deref(), Some("https://vlc.example"));
        // Only web addresses may be opened.
        assert_eq!(describe("gh", SourceKind::Homebrew).unwrap().homepage, None);
        assert_eq!(describe("gh", SourceKind::HomebrewFormula), None);
    }

    #[test]
    fn disabled_casks_are_reported_as_discontinued() {
        let writerside = app(
            "Writerside.app",
            "com.jetbrains.writerside-EAP",
            "2024.3",
            "",
        );
        assert_eq!(status(&writerside), UpdateStatus::Discontinued);
    }

    #[test]
    fn ambiguous_app_is_resolved_by_the_mapping() {
        let office = app("LibreOffice.app", "org.libreoffice.script", "25.2.1.2", "");
        assert!(
            matches!(status(&office), UpdateStatus::Outdated { latest, .. } if latest == "26.8.4")
        );
    }

    #[test]
    fn apps_from_installer_packages_are_claimed_by_bundle_id() {
        let tax = app("Tax 2027.app", "com.example.Tax2027", "34.01.1960", "");
        let source = CatalogSource::new(resolver());
        assert!(source.claims(&tax));
        assert_eq!(source.package(&tax).as_deref(), Some("tax-2027"));
        assert!(matches!(
            status(&tax),
            UpdateStatus::Outdated { major: false, .. }
        ));
    }

    #[test]
    fn microsoft_apps_are_claimed_by_their_own_source() {
        let word = app("Microsoft Word.app", "com.microsoft.Word", "16.1", "");
        let vlc = app("VLC.app", "org.videolan.vlc", "3.0.23", "");
        let source = MicrosoftSource::new(resolver());
        assert!(source.claims(&word));
        assert!(!source.claims(&vlc));
    }

    #[test]
    fn caskroom_separates_apps_from_packages() {
        let caskroom = TempDir::new().unwrap();
        let vlc = caskroom.path().join("vlc/3.0.1");
        fs::create_dir_all(&vlc).unwrap();
        fs::create_dir_all(caskroom.path().join("vlc/.metadata")).unwrap();
        symlink("/Applications/VLC.app", vlc.join("VLC.app")).unwrap();
        fs::create_dir_all(caskroom.path().join("temurin/27.0.1.1,3")).unwrap();

        // The app updated itself, although Homebrew still records 3.0.1.
        let apps = CaskroomApps::new(resolver(), caskroom.path());
        let current = app("VLC.app", "org.videolan.vlc", "3.0.24", "");
        assert!(apps.claims(&current));
        assert_eq!(apps.check(&[&current]).unwrap(), [UpdateStatus::UpToDate]);

        let packages = CaskroomPackages::new(resolver(), caskroom.path())
            .check()
            .unwrap();
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].name, "temurin");
        assert!(matches!(
            packages[0].status,
            UpdateStatus::Outdated { major: false, .. }
        ));
    }
}

//! Connects the parts of the core library for this Mac.

use std::env::consts::ARCH;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use directories::{BaseDirs, UserDirs};
use yaumm_core::catalog::{self, CatalogLoader};
use yaumm_core::check::{Report, SourceKind, UpdateChecker};
use yaumm_core::download::{Downloader, HttpSource};
use yaumm_core::fetch::UpdateFetcher;
use yaumm_core::gog::{GogClient, GogSession};
use yaumm_core::http::{HttpFetcher, HttpRedirectResolver, TextFetcher};
use yaumm_core::i18n::Language;
use yaumm_core::install::{
    AppBundleInstaller, AppReplacer, AppStoreHandover, AppleInspector, BackupStore,
    HomebrewInstaller, ProgramRunner, SdkmanInstaller, SystemRunningApps, ToolboxHandover,
    UpdateInstaller, WindowedHomebrewInstaller,
};
use yaumm_core::inventory::{AppFolderScanner, InventoryScanner};
use yaumm_core::locators::{CaskLocator, GogLocator, SdkmanLocator};
use yaumm_core::mapping::Mapping;
use yaumm_core::secrets::KeychainStore;
use yaumm_core::settings::Settings;
use yaumm_core::signature::AppleVerifier;
use yaumm_core::sources::{
    AppStoreSource, CaskResolver, CaskroomApps, CaskroomPackages, CatalogSource, FormulaSource,
    GogSource, MicrosoftSource, SdkmanSource, SystemSource, ToolboxSource,
};
use yaumm_core::tr;

use crate::tools::Tools;

const GLOBAL_PREFERENCES: &str = "Library/Preferences/.GlobalPreferences.plist";
const DEFAULT_COUNTRY: &str = "us";
const KEYCHAIN_SERVICE: &str = "YaUMM";
const KEYCHAIN_ACCOUNT: &str = "gog-refresh-token";
const CATALOG_KINDS: [SourceKind; 4] = [
    SourceKind::Catalog,
    SourceKind::Homebrew,
    SourceKind::Microsoft,
    SourceKind::JetBrainsToolbox,
];

pub type Fetcher = UpdateFetcher<HttpSource, AppleVerifier>;

/// Everything that checks and downloads have in common.
pub struct Environment {
    home: PathBuf,
    fetcher: Arc<dyn TextFetcher>,
    resolver: Arc<CaskResolver>,
    tools: Tools,
}

impl Environment {
    pub fn load() -> anyhow::Result<Self> {
        let directories = base_directories()?;
        let platform = catalog::platform_name(ARCH, &macos_version());
        let cache = directories.cache_dir().join("YaUMM");
        let catalog = CatalogLoader::new(&cache, platform)?.load()?;
        Ok(Self {
            tools: Tools::detect(directories.home_dir()),
            home: directories.home_dir().to_owned(),
            fetcher: Arc::new(HttpFetcher::new()?),
            resolver: Arc::new(CaskResolver::new(catalog, Mapping::built_in()?)),
        })
    }

    pub fn check(&self) -> Report {
        let folders = vec![
            PathBuf::from("/Applications"),
            self.home.join("Applications"),
        ];
        self.checker().run(&AppFolderScanner::new(folders).scan())
    }

    /// The order of the app sources decides who is responsible for an app.
    fn checker(&self) -> UpdateChecker {
        let resolver = || self.resolver.clone();
        let country = store_country(&self.home);
        let toolbox_state = self
            .home
            .join("Library/Application Support/JetBrains/Toolbox/state.json");

        let mut checker = UpdateChecker::default()
            .with_apps(SystemSource)
            .with_apps(AppStoreSource::new(self.fetcher.clone(), country));
        if let Some(prefix) = &self.tools.homebrew {
            let caskroom = prefix.join("Caskroom");
            checker = checker
                .with_apps(CaskroomApps::new(resolver(), &caskroom))
                .with_packages(CaskroomPackages::new(resolver(), caskroom))
                .with_packages(FormulaSource::new(prefix.join("bin/brew")));
        }
        if let Some(sdkman) = &self.tools.sdkman {
            checker = checker.with_packages(SdkmanSource::new(self.fetcher.clone(), sdkman));
        }
        checker
            .with_apps(ToolboxSource::new(resolver(), &toolbox_state))
            .with_apps(GogSource::new(self.fetcher.clone()))
            .with_apps(MicrosoftSource::new(resolver()))
            .with_apps(CatalogSource::new(resolver()))
    }

    pub fn update_fetcher(&self, directory: PathBuf) -> anyhow::Result<Fetcher> {
        let mut fetcher = gog_fetcher(directory)?;
        for kind in CATALOG_KINDS {
            fetcher = fetcher.with_locator(kind, CaskLocator::new(self.resolver.clone()));
        }
        if let Some(sdkman) = &self.tools.sdkman {
            let platform = fs::read_to_string(sdkman.join("var/platform")).unwrap_or_default();
            let locator = SdkmanLocator::new(
                self.fetcher.clone(),
                Arc::new(HttpRedirectResolver::new()?),
                platform.trim(),
            );
            fetcher = fetcher.with_locator(SourceKind::Sdkman, locator);
        }
        Ok(fetcher)
    }

    /// `runner` decides what happens to the output of other programs.
    pub fn update_installer(
        &self,
        runner: impl ProgramRunner + Clone + 'static,
        has_terminal: bool,
    ) -> anyhow::Result<UpdateInstaller> {
        let bundles = || -> anyhow::Result<AppBundleInstaller> {
            Ok(AppBundleInstaller::new(app_replacer()?, runner.clone()))
        };
        let mut installer = UpdateInstaller::default()
            .with(SourceKind::Catalog, bundles()?)
            .with(SourceKind::Microsoft, bundles()?)
            .with(SourceKind::Gog, bundles()?)
            .with(SourceKind::AppStore, AppStoreHandover::new(runner.clone()))
            .with(
                SourceKind::JetBrainsToolbox,
                ToolboxHandover::new(runner.clone()),
            );
        if let Some(sdkman) = &self.tools.sdkman {
            let sdkman = SdkmanInstaller::new(sdkman, runner.clone());
            installer = installer.with(SourceKind::Sdkman, sdkman);
        }
        if let Some(prefix) = &self.tools.homebrew {
            let brew = prefix.join("bin/brew");
            for kind in [SourceKind::Homebrew, SourceKind::HomebrewFormula] {
                installer = if has_terminal {
                    installer.with(kind, HomebrewInstaller::new(&brew, runner.clone()))
                } else {
                    installer.with(kind, WindowedHomebrewInstaller::new(&brew, runner.clone()))
                };
            }
        }
        Ok(installer)
    }

    pub fn tools(&self) -> &Tools {
        &self.tools
    }
}

pub fn app_replacer() -> anyhow::Result<AppReplacer> {
    Ok(AppReplacer::new(
        backup_store()?,
        AppleInspector::new(macos_version()),
        SystemRunningApps,
    ))
}

pub fn backup_store() -> anyhow::Result<BackupStore> {
    let folder = base_directories()?.data_dir().join("YaUMM/backups");
    Ok(BackupStore::new(folder))
}

/// A fetcher that only knows GOG and therefore needs no catalog.
pub fn gog_fetcher(directory: PathBuf) -> anyhow::Result<Fetcher> {
    let downloader = Downloader::new(HttpSource::new()?, directory);
    let locator = GogLocator::new(GogClient::new()?, gog_session()?);
    Ok(UpdateFetcher::new(downloader, AppleVerifier).with_locator(SourceKind::Gog, locator))
}

pub fn gog_session() -> anyhow::Result<GogSession<GogClient, KeychainStore>> {
    let store = KeychainStore::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT);
    Ok(GogSession::new(GogClient::new()?, store))
}

pub fn settings() -> anyhow::Result<Settings> {
    Ok(Settings::load(&settings_file()?)?)
}

/// Keeps all other settings, which may have been changed elsewhere.
pub fn change_settings(change: impl FnOnce(&mut Settings)) -> anyhow::Result<Settings> {
    let mut settings = settings()?;
    change(&mut settings);
    settings.save(&settings_file()?)?;
    Ok(settings)
}

/// The first language in the list of the system settings.
pub fn system_language() -> Language {
    let languages = base_directories().ok().and_then(|directories| {
        plist::Value::from_file(directories.home_dir().join(GLOBAL_PREFERENCES)).ok()
    });
    languages
        .as_ref()
        .and_then(|value| {
            value
                .as_dictionary()?
                .get("AppleLanguages")?
                .as_array()?
                .first()
        })
        .and_then(plist::Value::as_string)
        .map_or_else(Language::default, Language::from_tag)
}

fn settings_file() -> anyhow::Result<PathBuf> {
    Ok(base_directories()?.config_dir().join("YaUMM/settings.toml"))
}

/// The folder from the settings, or `~/Downloads/YaUMM`.
pub fn download_directory() -> anyhow::Result<PathBuf> {
    if let Some(directory) = settings()?.download_directory {
        return Ok(directory);
    }
    let directories = UserDirs::new()
        .with_context(|| tr!("Home folder not found", "Benutzerordner nicht gefunden"))?;
    let downloads = directories.download_dir().with_context(|| {
        tr!(
            "Downloads folder not found",
            "Download-Ordner nicht gefunden"
        )
    })?;
    Ok(downloads.join("YaUMM"))
}

fn base_directories() -> anyhow::Result<BaseDirs> {
    BaseDirs::new().with_context(|| tr!("Home folder not found", "Benutzerordner nicht gefunden"))
}

fn macos_version() -> String {
    preference(
        Path::new("/System/Library/CoreServices/SystemVersion.plist"),
        "ProductVersion",
    )
    .unwrap_or_default()
}

/// Derives the store country from the region of the user, e.g. `de_DE`.
fn store_country(home: &Path) -> String {
    let preferences = home.join(GLOBAL_PREFERENCES);
    preference(&preferences, "AppleLocale")
        .and_then(|locale| country_of(&locale))
        .unwrap_or_else(|| DEFAULT_COUNTRY.to_owned())
}

fn preference(file: &Path, key: &str) -> Option<String> {
    let value = plist::Value::from_file(file).ok()?;
    Some(value.as_dictionary()?.get(key)?.as_string()?.to_owned())
}

fn country_of(locale: &str) -> Option<String> {
    let region = locale.split('@').next()?.rsplit(['_', '-']).next()?;
    let is_country = region.len() == 2 && region.chars().all(|c| c.is_ascii_uppercase());
    is_country.then(|| region.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn country_is_read_from_the_locale() {
        assert_eq!(country_of("de_DE").as_deref(), Some("de"));
        assert_eq!(country_of("en_US@currency=EUR").as_deref(), Some("us"));
        assert_eq!(country_of("zh-Hans_CN").as_deref(), Some("cn"));
        assert_eq!(country_of("de"), None);
    }
}

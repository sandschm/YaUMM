//! The Homebrew cask catalog as a source of current versions.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use serde::Deserialize;
use serde_json::value::RawValue;
use thiserror::Error;

use crate::http;
use crate::tr;

const CATALOG_URL: &str = "https://formulae.brew.sh/api/cask.json";
const TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("{}", tr!("Homebrew catalog not reachable: {}", "Homebrew-Katalog nicht erreichbar: {}", .0))]
    Http(#[from] reqwest::Error),
    #[error("{}", tr!("Homebrew catalog not readable: {}", "Homebrew-Katalog nicht lesbar: {}", .0))]
    InvalidResponse(#[from] serde_json::Error),
    #[error("{}", tr!("Cache not usable: {}", "Zwischenspeicher nicht nutzbar: {}", .0))]
    Cache(#[from] io::Error),
}

#[derive(Debug, Clone, Deserialize)]
pub struct Cask {
    pub token: String,
    pub version: String,
    pub url: Option<String>,
    /// `no_check` if the publisher replaces the file without notice.
    pub sha256: Option<String>,
    #[serde(default)]
    variations: HashMap<String, Variation>,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    artifacts: Vec<Artifact>,
}

/// Differences for older systems or other processors.
#[derive(Debug, Clone, Deserialize)]
struct Variation {
    version: Option<String>,
    url: Option<String>,
    sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Artifact {
    app: Option<Vec<AppArtifact>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum AppArtifact {
    Name(String),
    Options { target: Option<String> },
}

impl Cask {
    fn for_platform(mut self, platform: &str) -> Self {
        if let Some(variation) = self.variations.remove(platform) {
            self.version = variation.version.unwrap_or(self.version);
            self.url = variation.url.or(self.url);
            self.sha256 = variation.sha256.or(self.sha256);
        }
        self.variations.clear();
        self
    }

    /// File names under which this cask installs its apps.
    fn app_names(&self) -> impl Iterator<Item = String> {
        self.artifacts
            .iter()
            .filter_map(|artifact| artifact.app.as_ref())
            .filter_map(|parts| {
                let renamed = parts.iter().find_map(|part| match part {
                    AppArtifact::Options { target } => target.as_deref(),
                    AppArtifact::Name(_) => None,
                });
                let original = parts.iter().find_map(|part| match part {
                    AppArtifact::Name(name) => Some(name.as_str()),
                    AppArtifact::Options { .. } => None,
                });
                let name = Path::new(renamed.or(original)?).file_name()?;
                Some(name.to_string_lossy().to_lowercase())
            })
    }

    /// Alternative channels carry an `@`, e.g. `firefox@beta`.
    fn is_main_channel(&self) -> bool {
        !self.token.contains('@')
    }
}

#[derive(Debug)]
pub struct Catalog {
    casks: HashMap<String, Cask>,
    tokens_by_app: HashMap<String, Vec<String>>,
}

impl Catalog {
    /// `platform` is Homebrew's name for this Mac, e.g. `arm64_tahoe`.
    pub fn parse(json: &str, platform: &str) -> Result<Self, serde_json::Error> {
        // Read one by one, so that a single odd entry does not hide all others.
        let entries: Vec<&RawValue> = serde_json::from_str(json)?;
        let casks: Vec<Cask> = entries
            .into_iter()
            .filter_map(|entry| serde_json::from_str::<Cask>(entry.get()).ok())
            .map(|cask| cask.for_platform(platform))
            .collect();
        let mut tokens_by_app: HashMap<String, Vec<String>> = HashMap::new();
        for cask in &casks {
            for name in cask.app_names() {
                tokens_by_app
                    .entry(name)
                    .or_default()
                    .push(cask.token.clone());
            }
        }
        Ok(Self {
            casks: casks
                .into_iter()
                .map(|cask| (cask.token.clone(), cask))
                .collect(),
            tokens_by_app,
        })
    }

    pub fn by_token(&self, token: &str) -> Option<&Cask> {
        self.casks.get(token)
    }

    /// Finds the cask of an app, unless several casks are equally plausible.
    pub fn by_app_name(&self, file_name: &str) -> Option<&Cask> {
        let candidates: Vec<&Cask> = self
            .tokens_by_app
            .get(&file_name.to_lowercase())?
            .iter()
            .filter_map(|token| self.casks.get(token))
            .collect();
        only(candidates.iter().filter(|cask| cask.is_main_channel()))
            .or_else(|| only(candidates.iter()))
            .copied()
    }
}

/// Homebrew's name for a Mac. The catalog describes the newest system on
/// Apple silicon by default, so unknown systems need no special treatment.
pub fn platform_name(processor: &str, macos_version: &str) -> String {
    let system = match macos_version.split('.').next() {
        Some("14") => "sonoma",
        Some("15") => "sequoia",
        Some("26") => "tahoe",
        _ => "golden_gate",
    };
    if processor == "aarch64" {
        format!("arm64_{system}")
    } else {
        system.to_owned()
    }
}

fn only<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

/// Downloads the catalog only if it changed since the last time.
#[derive(Debug)]
pub struct CatalogLoader {
    http: Client,
    catalog_file: PathBuf,
    etag_file: PathBuf,
    platform: String,
}

impl CatalogLoader {
    pub fn new(cache_directory: &Path, platform: impl Into<String>) -> Result<Self, CatalogError> {
        Ok(Self {
            http: http::client(TIMEOUT)?,
            catalog_file: cache_directory.join("cask.json"),
            etag_file: cache_directory.join("cask.etag"),
            platform: platform.into(),
        })
    }

    pub fn load(&self) -> Result<Catalog, CatalogError> {
        let cached = fs::read_to_string(&self.catalog_file).ok();
        let etag = fs::read_to_string(&self.etag_file).ok();
        let request = self.http.get(CATALOG_URL);
        let request = match (&cached, etag) {
            (Some(_), Some(etag)) => request.header(IF_NONE_MATCH, etag),
            _ => request,
        };
        let response = request.send()?.error_for_status()?;
        if response.status() == StatusCode::NOT_MODIFIED
            && let Some(json) = cached
        {
            return Ok(Catalog::parse(&json, &self.platform)?);
        }
        let etag = response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let json = response.text()?;
        // Parsed first, so that a broken answer never reaches the cache.
        let catalog = Catalog::parse(&json, &self.platform)?;
        self.store(&json, etag.as_deref())?;
        Ok(catalog)
    }

    fn store(&self, json: &str, etag: Option<&str>) -> Result<(), io::Error> {
        if let Some(directory) = self.catalog_file.parent() {
            fs::create_dir_all(directory)?;
        }
        // Without a matching tag an interrupted write is simply repeated.
        if self.etag_file.exists() {
            fs::remove_file(&self.etag_file)?;
        }
        fs::write(&self.catalog_file, json)?;
        etag.map_or(Ok(()), |etag| fs::write(&self.etag_file, etag))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SAMPLE: &str = r#"[
        {"token":"vlc","version":"3.0.24","url":"https://x.example/arm.dmg","sha256":"aa",
         "variations":{"tahoe":{"url":"https://x.example/intel.dmg","sha256":"bb"}},"artifacts":[{"app":["VLC.app"],"target":"/Applications/VLC.app"}]},
        {"token":"vlc@nightly","version":"4.0.0","disabled":true,"artifacts":[{"app":["VLC.app"]}]},
        {"token":"writerside","version":"2024.3,243.1","disabled":true,
         "artifacts":[{"app":["Writerside 2024.3 EAP.app",{"target":"Writerside.app"}]},{"zap":[{"trash":"x"}]}]},
        {"token":"threema@beta","version":"2.0-beta68","artifacts":[{"app":["Threema Beta.app"]}]},
        {"token":"libreoffice","version":"26.8.4","artifacts":[{"app":["LibreOffice.app"]}]},
        {"token":"libreoffice-still","version":"26.2.1","artifacts":[{"app":["LibreOffice.app"]}]},
        {"token":"brave-browser","version":"1.101.68.0,201.68","artifacts":[{"app":["Brave Browser.app"]}]},
        {"token":"microsoft-word","version":"16.118.26121439","artifacts":[{"pkg":["Word.pkg"]}]},
        {"token":"temurin","version":"27.0.1.1,4","artifacts":[{"pkg":["OpenJDK.pkg"]}]}
    ]"#;

    #[test]
    fn download_matches_the_platform() {
        let url = |platform| {
            let catalog = Catalog::parse(SAMPLE, platform).unwrap();
            catalog.by_token("vlc").unwrap().url.clone().unwrap()
        };
        assert_eq!(url("arm64_tahoe"), "https://x.example/arm.dmg");
        assert_eq!(url("tahoe"), "https://x.example/intel.dmg");
        assert_eq!(platform_name("aarch64", "27.3.1"), "arm64_golden_gate");
        assert_eq!(platform_name("x86_64", "15.1"), "sequoia");
    }

    #[test]
    fn odd_entries_do_not_hide_the_others() {
        let json = r#"[{"token":"a","version":null},{"token":"b","version":"1","url":null,"sha256":null}]"#;
        let catalog = Catalog::parse(json, "arm64_tahoe").unwrap();
        assert!(catalog.by_token("a").is_none());
        assert_eq!(catalog.by_token("b").unwrap().url, None);
        assert!(Catalog::parse("<html>", "arm64_tahoe").is_err());
    }

    #[test]
    fn main_channel_is_preferred() {
        let catalog = Catalog::parse(SAMPLE, "arm64_tahoe").unwrap();
        assert_eq!(catalog.by_app_name("VLC.app").unwrap().token, "vlc");
        assert_eq!(
            catalog.by_app_name("threema beta.app").unwrap().token,
            "threema@beta"
        );
    }

    #[test]
    fn renamed_apps_are_found_under_their_new_name() {
        let catalog = Catalog::parse(SAMPLE, "arm64_tahoe").unwrap();
        assert!(catalog.by_app_name("Writerside.app").unwrap().disabled);
        assert!(catalog.by_app_name("Writerside 2024.3 EAP.app").is_none());
    }

    #[test]
    fn ambiguous_names_are_not_guessed() {
        let catalog = Catalog::parse(SAMPLE, "arm64_tahoe").unwrap();
        assert!(catalog.by_app_name("LibreOffice.app").is_none());
    }
}

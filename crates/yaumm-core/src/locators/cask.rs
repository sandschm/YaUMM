//! Downloads from the Homebrew catalog, straight from the publisher.

use std::sync::Arc;

use super::package;
use crate::check::CheckEntry;
use crate::checksum::{Algorithm, Checksum};
use crate::download::{DownloadRequest, FileName, safe_name};
use crate::fetch::{DownloadLocator, FetchError};
use crate::signature::Publisher;
use crate::sources::CaskResolver;
use crate::tr;

const FOLDER: &str = "apps";

#[derive(Debug)]
pub struct CaskLocator(Arc<CaskResolver>);

impl CaskLocator {
    pub fn new(resolver: Arc<CaskResolver>) -> Self {
        Self(resolver)
    }
}

impl DownloadLocator for CaskLocator {
    fn locate(&self, entry: &CheckEntry) -> Result<Vec<DownloadRequest>, FetchError> {
        let cask = self.0.by_token(package(entry)?).ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "No longer in the Homebrew catalog",
                "Nicht mehr im Homebrew-Katalog"
            ))
        })?;
        if cask.disabled {
            return Err(FetchError::NotAvailable(tr!(
                "No longer offered by the publisher",
                "Wird vom Hersteller nicht mehr angeboten"
            )));
        }
        let url = cask.url.clone().ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "The catalog has no download address",
                "Der Katalog nennt keine Download-Adresse"
            ))
        })?;
        let version = cask.version.split(',').next().unwrap_or_default();
        Ok(vec![DownloadRequest {
            url,
            file_name: FileName::Stem(safe_name(&format!("{}-{version}", entry.name))),
            folder: FOLDER,
            checksum: cask
                .sha256
                .as_deref()
                .and_then(|text| Checksum::parse(Algorithm::Sha256, text)),
            publisher: entry
                .path
                .clone()
                .map_or(Publisher::Unknown, Publisher::SameAs),
        }])
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::Catalog;
    use crate::check::{SourceKind, UpdateStatus};
    use crate::mapping::Mapping;

    #[test]
    fn catalog_entry_becomes_a_request() {
        let hash = "a".repeat(64);
        let json = format!(
            r#"[{{"token":"demo","version":"2.0,77","url":"https://x.example/get.php","sha256":"{hash}"}},
                {{"token":"old","version":"1","disabled":true}}]"#
        );
        let resolver = CaskResolver::new(
            Catalog::parse(&json, "arm64_tahoe").unwrap(),
            Mapping::default(),
        );
        let locator = CaskLocator::new(Arc::new(resolver));
        let entry = |token: Option<&str>| CheckEntry {
            name: "Demo: App".to_owned(),
            source: SourceKind::Catalog,
            package: token.map(str::to_owned),
            path: Some(PathBuf::from("/Applications/Demo.app")),
            installed: None,
            status: UpdateStatus::UpToDate,
        };
        let request = locator.locate(&entry(Some("demo"))).unwrap().remove(0);
        assert_eq!(
            request.file_name,
            FileName::Stem("Demo__App-2.0".to_owned())
        );
        assert_eq!(request.checksum, Checksum::parse(Algorithm::Sha256, &hash));
        assert_eq!(
            request.publisher,
            Publisher::SameAs(PathBuf::from("/Applications/Demo.app"))
        );
        assert!(locator.locate(&entry(Some("old"))).is_err());
        assert!(locator.locate(&entry(None)).is_err());
    }
}

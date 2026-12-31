//! Packages from the source that the user assigned.

use std::sync::Arc;

use super::package;
use crate::check::CheckEntry;
use crate::custom::CustomSource;
use crate::download::{DownloadRequest, FileName, safe_name};
use crate::fetch::{DownloadLocator, FetchError};
use crate::releases::ReleaseFinder;
use crate::signature::Publisher;

const FOLDER: &str = "apps";

pub struct ReleaseLocator(Arc<ReleaseFinder>);

impl ReleaseLocator {
    pub fn new(finder: Arc<ReleaseFinder>) -> Self {
        Self(finder)
    }
}

impl DownloadLocator for ReleaseLocator {
    fn locate(&self, entry: &CheckEntry) -> Result<Vec<DownloadRequest>, FetchError> {
        let not_available = |error: String| FetchError::NotAvailable(error);
        let source: CustomSource = package(entry)?
            .parse()
            .map_err(|error| not_available(format!("{error}")))?;
        let release = self
            .0
            .newest(&source)
            .map_err(|error| not_available(error.to_string()))?;
        let package = release
            .package
            .map_err(|problem| not_available(problem.to_string()))?;
        let stem = safe_name(&format!("{}-{}", entry.name, release.version));
        Ok(vec![DownloadRequest {
            url: package.url,
            file_name: FileName::Stem(stem),
            folder: FOLDER,
            checksum: package.checksum,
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
    use crate::check::{SourceKind, UpdateStatus};
    use crate::sources::testing::FakeFetcher;

    fn locate(assets: &str) -> Result<DownloadRequest, FetchError> {
        let json = format!(r#"{{"tag_name":"v2.1","assets":[{assets}]}}"#);
        let fetcher = FakeFetcher(vec![("a/demo", Box::leak(json.into_boxed_str()))]);
        let entry = CheckEntry {
            name: "Demo App".to_owned(),
            source: SourceKind::Custom,
            package: Some("a/demo".to_owned()),
            path: Some(PathBuf::from("/Applications/Demo App.app")),
            installed: None,
            status: UpdateStatus::UpToDate,
        };
        let finder = ReleaseFinder::new(Arc::new(fetcher), "aarch64", "27.3");
        ReleaseLocator::new(Arc::new(finder))
            .locate(&entry)
            .map(|mut requests| requests.remove(0))
    }

    #[test]
    fn publisher_has_to_stay_the_same() {
        let request =
            locate(r#"{"name":"D.dmg","browser_download_url":"https://x.example/D.dmg"}"#).unwrap();
        assert_eq!(request.url, "https://x.example/D.dmg");
        assert_eq!(request.file_name, FileName::Stem("Demo_App-2.1".to_owned()));
        let installed = PathBuf::from("/Applications/Demo App.app");
        assert_eq!(request.publisher, Publisher::SameAs(installed));
    }

    #[test]
    fn missing_and_ambiguous_packages_are_explained() {
        assert!(locate("").is_err());
        let error = locate(
            r#"{"name":"A.dmg","browser_download_url":"x"},{"name":"B.dmg","browser_download_url":"x"}"#,
        )
        .unwrap_err();
        assert!(error.to_string().contains("A.dmg, B.dmg"));
    }
}

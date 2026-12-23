//! Original archives of the tools that SDKMAN manages.

use std::sync::Arc;

use url::Url;

use super::package;
use crate::check::CheckEntry;
use crate::checksum::{Algorithm, Checksum};
use crate::download::{DownloadRequest, FileName, safe_name};
use crate::fetch::{DownloadLocator, FetchError};
use crate::http::{RedirectResolver, TextFetcher};
use crate::signature::Publisher;
use crate::tr;

const FOLDER: &str = "sdkman";
const BROKER_URL: &str = "https://api.sdkman.io/2/broker/download";
/// Servers that publish a checksum next to each file.
const CHECKSUM_FILES: [(&str, &str, Algorithm); 2] = [
    ("repo.maven.apache.org", "sha512", Algorithm::Sha512),
    ("services.gradle.org", "sha256", Algorithm::Sha256),
];

pub struct SdkmanLocator {
    fetcher: Arc<dyn TextFetcher>,
    redirects: Arc<dyn RedirectResolver>,
    platform: String,
}

impl SdkmanLocator {
    /// `platform` is SDKMAN's own name for this Mac, e.g. `darwinarm64`.
    pub fn new(
        fetcher: Arc<dyn TextFetcher>,
        redirects: Arc<dyn RedirectResolver>,
        platform: impl Into<String>,
    ) -> Self {
        Self {
            fetcher,
            redirects,
            platform: platform.into(),
        }
    }

    fn checksum(&self, address: &str) -> Result<Option<Checksum>, FetchError> {
        let host = Url::parse(address)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        let known = CHECKSUM_FILES
            .iter()
            .find(|(server, _, _)| host.as_deref() == Some(*server));
        let Some((_, extension, algorithm)) = known else {
            return Ok(None);
        };
        let text = self.fetcher.fetch(&format!("{address}.{extension}"))?;
        // A server that should have a checksum but sends something else is
        // suspicious, so this must not pass as "no checksum available".
        Checksum::parse(*algorithm, &text).map(Some).ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "The published checksum is not readable",
                "Die veröffentlichte Prüfsumme ist nicht lesbar"
            ))
        })
    }
}

impl DownloadLocator for SdkmanLocator {
    fn locate(&self, entry: &CheckEntry) -> Result<Vec<DownloadRequest>, FetchError> {
        let package = package(entry)?;
        let broker = format!("{BROKER_URL}/{package}/{}", self.platform);
        let url = self.redirects.target(&broker)?.ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "SDKMAN does not offer {package}",
                "SDKMAN bietet {package} nicht an"
            ))
        })?;
        // Only Java is signed. The other tools consist of scripts and archives.
        let java = entry.path.as_ref().map(|path| path.join("bin/java"));
        Ok(vec![DownloadRequest {
            checksum: self.checksum(&url)?,
            url,
            file_name: FileName::Stem(safe_name(&package.replace('/', "-"))),
            folder: FOLDER,
            publisher: java
                .filter(|path| path.exists())
                .map_or(Publisher::Unknown, Publisher::SameAs),
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{SourceKind, UpdateStatus};
    use crate::http::HttpError;
    use crate::sources::testing::FakeFetcher;

    struct FixedRedirect(Option<&'static str>);

    impl RedirectResolver for FixedRedirect {
        fn target(&self, _url: &str) -> Result<Option<String>, HttpError> {
            Ok(self.0.map(str::to_owned))
        }
    }

    fn locate(
        target: Option<&'static str>,
        checksum: &'static str,
    ) -> Result<DownloadRequest, FetchError> {
        let entry = CheckEntry {
            name: "maven 3".to_owned(),
            source: SourceKind::Sdkman,
            package: Some("maven/3.10.3".to_owned()),
            path: None,
            installed: None,
            status: UpdateStatus::UpToDate,
        };
        SdkmanLocator::new(
            Arc::new(FakeFetcher(vec![(".zip.sha512", checksum)])),
            Arc::new(FixedRedirect(target)),
            "darwinarm64",
        )
        .locate(&entry)
        .map(|mut requests| requests.remove(0))
    }

    #[test]
    fn published_checksum_is_used() {
        const HASH: &str = concat!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        );
        let maven = Some("https://repo.maven.apache.org/x/maven.zip");
        let request = locate(maven, HASH).unwrap();
        assert_eq!(request.checksum, Checksum::parse(Algorithm::Sha512, HASH));
        assert_eq!(request.file_name, FileName::Stem("maven-3.10.3".to_owned()));
        assert!(locate(maven, "<html>").is_err());
    }

    #[test]
    fn other_servers_have_no_checksum_and_missing_versions_fail() {
        let request = locate(Some("https://corretto.aws/x/jdk.tar.gz"), "").unwrap();
        assert_eq!(request.checksum, None);
        assert!(locate(None, "").is_err());
    }
}

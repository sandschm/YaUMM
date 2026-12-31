//! Finds out what is new in a version.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use url::Url;

use super::text::{self, Block};
use super::{ReleaseError, github, sparkle};
use crate::check::{CheckEntry, SourceKind, UpdateStatus};
use crate::custom::{CustomSource, FeedAddress, Repository};
use crate::http::TextFetcher;
use crate::inventory;
use crate::sources::{CaskResolver, app_store_address};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: String,
    /// Empty if the publisher only shows pictures or tables.
    pub blocks: Vec<Block>,
    /// Where the whole text stands. Always uses HTTPS.
    pub page: Option<String>,
}

/// Where the notes of a version are published.
#[derive(Debug, PartialEq, Eq)]
enum Origin {
    Newest(Repository),
    Tag(Repository, String),
    Feed(FeedAddress),
    AppStore(String),
}

/// Whether it makes sense to look for notes.
pub fn has_release_notes(source: SourceKind) -> bool {
    match source {
        SourceKind::Catalog
        | SourceKind::Custom
        | SourceKind::Homebrew
        | SourceKind::Microsoft
        | SourceKind::JetBrainsToolbox
        | SourceKind::AppStore => true,
        SourceKind::HomebrewFormula
        | SourceKind::Sdkman
        | SourceKind::Gog
        | SourceKind::System
        | SourceKind::None => false,
    }
}

pub struct ReleaseNotesFinder {
    fetcher: Arc<dyn TextFetcher>,
    resolver: Arc<CaskResolver>,
    country: String,
}

impl fmt::Debug for ReleaseNotesFinder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReleaseNotesFinder")
            .finish_non_exhaustive()
    }
}

impl ReleaseNotesFinder {
    /// `country` is the two-letter code of the user's App Store.
    pub fn new(
        fetcher: Arc<dyn TextFetcher>,
        resolver: Arc<CaskResolver>,
        country: impl Into<String>,
    ) -> Self {
        Self {
            fetcher,
            resolver,
            country: country.into(),
        }
    }

    /// Describes the available version, or the installed one if there is no
    /// update. Returns `None` if nobody publishes notes that YaUMM can read.
    pub fn find(&self, entry: &CheckEntry) -> Result<Option<ReleaseNotes>, ReleaseError> {
        let Some(origin) = self.origin(entry) else {
            return Ok(None);
        };
        let result = match &origin {
            Origin::Newest(repository) => self.read_github(&github::address(repository)),
            Origin::Tag(repository, tag) => self.read_github(&github::address_of(repository, tag)),
            Origin::Feed(address) => self.read_feed(address, entry),
            Origin::AppStore(bundle_id) => self.read_app_store(bundle_id),
        };
        match result {
            Err(ReleaseError::NoRelease) => Ok(None),
            // Some apps misuse the entry for the feed for something else.
            Err(ReleaseError::InvalidResponse(_)) if entry.source != SourceKind::Custom => Ok(None),
            result => result,
        }
    }

    fn origin(&self, entry: &CheckEntry) -> Option<Origin> {
        match entry.source {
            SourceKind::Custom => match entry.package.as_deref()?.parse().ok()? {
                CustomSource::GitHub(repository) => Some(Origin::Newest(repository)),
                CustomSource::Sparkle(address) => Some(Origin::Feed(address)),
            },
            SourceKind::AppStore => {
                inventory::bundle_id(entry.path.as_deref()?).map(Origin::AppStore)
            }
            _ => {
                let download = self.resolver.download_address(entry)?;
                github_release(download).or_else(|| {
                    let feed = inventory::update_feed(entry.path.as_deref()?)?;
                    FeedAddress::try_from(feed).ok().map(Origin::Feed)
                })
            }
        }
    }

    fn read_github(&self, address: &str) -> Result<Option<ReleaseNotes>, ReleaseError> {
        let json = self.fetcher.fetch(address).map_err(github::explain)?;
        github::notes(&json).map(Some)
    }

    fn read_feed(
        &self,
        address: &FeedAddress,
        entry: &CheckEntry,
    ) -> Result<Option<ReleaseNotes>, ReleaseError> {
        let fetch = |address: &str| self.fetcher.fetch(address).map_err(ReleaseError::Http);
        let version = match &entry.status {
            UpdateStatus::Outdated { latest, .. } => latest,
            _ => match &entry.installed {
                Some(installed) => installed,
                None => return Ok(None),
            },
        };
        let xml = fetch(address.as_str())?;
        let Some(notes) = sparkle::notes(&xml, version)? else {
            return Ok(None);
        };
        let page = notes
            .page
            .and_then(|page| secure(&Url::parse(address.as_str()).ok()?.join(&page).ok()?));
        let content = match (notes.text, &page) {
            (Some(text), _) => text,
            (None, Some(page)) => fetch(page)?,
            (None, None) => return Ok(None),
        };
        let blocks = if text::is_html(&content) {
            text::from_html(&content)
        } else {
            text::from_markdown(&content)
        };
        Ok(Some(ReleaseNotes {
            version: version.clone(),
            blocks,
            page,
        }))
    }

    fn read_app_store(&self, bundle_id: &str) -> Result<Option<ReleaseNotes>, ReleaseError> {
        let address = app_store_address(&[bundle_id], &self.country);
        let json = self.fetcher.fetch(&address).map_err(ReleaseError::Http)?;
        let lookup: Lookup = serde_json::from_str(&json)
            .map_err(|error| ReleaseError::InvalidResponse(error.to_string()))?;
        Ok(lookup.results.into_iter().next().and_then(|app| {
            Some(ReleaseNotes {
                version: app.version,
                blocks: text::from_markdown(&app.release_notes?),
                page: app.page.and_then(|page| secure(&Url::parse(&page).ok()?)),
            })
        }))
    }
}

#[derive(Deserialize)]
struct Lookup {
    results: Vec<StoreApp>,
}

#[derive(Deserialize)]
struct StoreApp {
    version: String,
    #[serde(rename = "releaseNotes")]
    release_notes: Option<String>,
    #[serde(rename = "trackViewUrl")]
    page: Option<String>,
}

/// Many old addresses have not been updated, although the server can do HTTPS.
fn secure(address: &Url) -> Option<String> {
    let mut address = address.clone();
    if address.scheme() == "http" {
        address.set_scheme("https").ok()?;
    }
    (address.scheme() == "https").then(|| address.into())
}

/// Recognizes `https://github.com/<owner>/<project>/releases/download/<tag>/<file>`.
fn github_release(download: &str) -> Option<Origin> {
    let url = Url::parse(download).ok()?;
    let segments: Vec<&str> = url.path_segments()?.collect();
    match segments.as_slice() {
        [owner, project, "releases", "download", tag, _] if url.host_str()? == "github.com" => {
            let repository = Repository::try_from(format!("{owner}/{project}")).ok()?;
            Some(Origin::Tag(repository, (*tag).to_owned()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::TempDir;

    use super::*;
    use crate::catalog::Catalog;
    use crate::mapping::Mapping;
    use crate::sources::testing::FakeFetcher;

    const CATALOG: &str = r#"[
        {"token": "demo", "version": "2.0",
         "url": "https://github.com/a/demo/releases/download/v2.0%2B1/Demo.dmg"},
        {"token": "other", "version": "2.0", "url": "https://x.example/Other.dmg"}
    ]"#;

    fn finder(answers: Vec<(&'static str, &'static str)>) -> ReleaseNotesFinder {
        let catalog = Catalog::parse(CATALOG, "arm64_tahoe").unwrap();
        let resolver = CaskResolver::new(catalog, Mapping::built_in().unwrap());
        ReleaseNotesFinder::new(Arc::new(FakeFetcher(answers)), Arc::new(resolver), "de")
    }

    fn entry(source: SourceKind, package: &str, path: Option<&Path>) -> CheckEntry {
        CheckEntry {
            name: "Demo".to_owned(),
            source,
            package: Some(package.to_owned()),
            path: path.map(Path::to_owned),
            installed: Some("1.0".to_owned()),
            status: UpdateStatus::Outdated {
                latest: "2.0".to_owned(),
                major: true,
            },
        }
    }

    fn app(feed: &str) -> TempDir {
        let app = TempDir::new().unwrap();
        fs::create_dir(app.path().join("Contents")).unwrap();
        let info = format!(
            "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>x.demo</string>\
             <key>SUFeedURL</key><string>{feed}</string></dict></plist>"
        );
        fs::write(app.path().join("Contents/Info.plist"), info).unwrap();
        app
    }

    #[test]
    fn github_describes_the_offered_version() {
        let finder = finder(vec![(
            "/repos/a/demo/releases/tags/v2.0%2B1",
            r##"{"tag_name": "v2.0+1", "body": "# New\n- Faster",
                "html_url": "https://github.com/a/demo/releases/tag/v2.0+1"}"##,
        )]);
        let notes = finder.find(&entry(SourceKind::Catalog, "demo", None));
        let notes = notes.unwrap().unwrap();
        assert_eq!(notes.version, "2.0+1");
        assert_eq!(notes.blocks.len(), 2);
        assert!(
            notes
                .page
                .unwrap()
                .starts_with("https://github.com/a/demo/")
        );
    }

    #[test]
    fn own_feed_of_an_app_leads_to_the_notes() {
        let feed = r#"<rss><channel><description>Feed</description>
            <item><sparkle:version>3</sparkle:version><description>Too new</description></item>
            <item><enclosure sparkle:version="2.0" url="a.zip"/>
              <sparkle:releaseNotesLink> http://x.example/2.html </sparkle:releaseNotesLink></item>
            </channel></rss>"#;
        let finder = finder(vec![
            ("appcast.xml", feed),
            ("https://x.example/2.html", "<ul><li>Better</li></ul>"),
        ]);
        let app = app("https://x.example/appcast.xml");
        let notes = finder.find(&entry(SourceKind::Catalog, "other", Some(app.path())));
        let notes = notes.unwrap().unwrap();
        assert_eq!(notes.page.as_deref(), Some("https://x.example/2.html"));
        let better = Block::Point {
            depth: 0,
            text: "Better".to_owned(),
        };
        assert_eq!(notes.blocks, [better]);
    }

    #[test]
    fn notes_inside_of_a_feed_are_read() {
        let feed = r"<rss><channel><item><sparkle:version>7</sparkle:version>
            <sparkle:shortVersionString>2.0</sparkle:shortVersionString>
            <description>&lt;p&gt;Now &amp;amp; then&lt;/p&gt;</description></item></channel></rss>";
        let finder = finder(vec![("appcast.xml", feed)]);
        let source = "https://x.example/appcast.xml";
        let notes = finder.find(&entry(SourceKind::Custom, source, None));
        let blocks = notes.unwrap().unwrap().blocks;
        assert_eq!(blocks, [Block::Paragraph("Now & then".to_owned())]);
    }

    #[test]
    fn app_store_describes_its_newest_version() {
        let finder = finder(vec![(
            "bundleId=x.demo&country=de",
            r#"{"results": [{"version": "2.0", "releaseNotes": "Neu:\n• Schneller",
                "trackViewUrl": "https://apps.apple.com/de/app/id1"}]}"#,
        )]);
        let app = app("");
        let notes = finder.find(&entry(SourceKind::AppStore, "", Some(app.path())));
        assert_eq!(notes.unwrap().unwrap().blocks.len(), 2);
    }

    #[test]
    fn missing_or_strange_answers_are_no_error() {
        let finder = finder(vec![("strange", "no feed")]);
        for (source, package, feed) in [
            (SourceKind::HomebrewFormula, "demo", ""),
            (SourceKind::None, "demo", ""),
            (SourceKind::Catalog, "other", ""),
            (SourceKind::Catalog, "other", "http://x.example/strange"),
            (SourceKind::Catalog, "other", "https://x.example/strange"),
        ] {
            let app = app(feed);
            let notes = finder.find(&entry(source, package, Some(app.path())));
            assert_eq!(notes.unwrap(), None, "{source:?} {feed}");
        }
    }
}

//! Update sources that the user assigned to single apps.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::tr;

/// YaUMM knows its own source, like any other app from GitHub.
pub const OWN_BUNDLE_ID: &str = "io.github.sandschm.yaumm";
const OWN_REPOSITORY: &str = "sandschm/YaUMM";
const GITHUB_HOSTS: [&str; 2] = ["github.com", "www.github.com"];
/// Pages of a project that people copy from the address bar.
const GITHUB_PAGES: [&str; 4] = ["releases", "tags", "tree", "blob"];

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InvalidSource {
    #[error("{}", tr!("Only addresses with https:// are possible", "Nur Adressen mit https:// sind möglich"))]
    NotSecure,
    #[error("{}", tr!("Please enter a GitHub project (owner/project) or the https address of a Sparkle feed", "Bitte ein GitHub-Projekt (besitzer/projekt) oder die https-Adresse eines Sparkle-Feeds eingeben"))]
    Unknown,
}

/// Where the updates of an app are published.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CustomSource {
    GitHub(Repository),
    Sparkle(FeedAddress),
}

/// A project on GitHub, e.g. `sandschm/YaUMM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Repository(String);

/// The address of a Sparkle feed. Always uses HTTPS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FeedAddress(String);

impl Repository {
    /// The name becomes part of an address, so nothing else may get in.
    fn new(owner: &str, project: &str) -> Option<Self> {
        let project = project.strip_suffix(".git").unwrap_or(project);
        let is_word = |text: &str, extra: &[char]| {
            !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
        };
        let is_valid = is_word(owner, &['-'])
            && is_word(project, &['-', '_', '.'])
            && !project.chars().all(|c| c == '.');
        is_valid.then(|| Self(format!("{owner}/{project}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FeedAddress {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Repository {
    type Error = InvalidSource;

    fn try_from(text: String) -> Result<Self, InvalidSource> {
        text.split_once('/')
            .and_then(|(owner, project)| Self::new(owner, project))
            .ok_or(InvalidSource::Unknown)
    }
}

impl TryFrom<String> for FeedAddress {
    type Error = InvalidSource;

    fn try_from(text: String) -> Result<Self, InvalidSource> {
        let url = Url::parse(&text).map_err(|_| InvalidSource::Unknown)?;
        match url.scheme() {
            "https" => Ok(Self(url.into())),
            "http" => Err(InvalidSource::NotSecure),
            _ => Err(InvalidSource::Unknown),
        }
    }
}

impl From<Repository> for String {
    fn from(repository: Repository) -> Self {
        repository.0
    }
}

impl From<FeedAddress> for String {
    fn from(address: FeedAddress) -> Self {
        address.0
    }
}

impl CustomSource {
    fn own() -> Self {
        Self::GitHub(Repository(OWN_REPOSITORY.to_owned()))
    }
}

/// Whether this is the source that YaUMM brings along, so that there is
/// nothing to remove.
pub fn is_built_in(source: Option<&str>) -> bool {
    source == Some(OWN_REPOSITORY)
}

/// Can be read back with [`FromStr`].
impl fmt::Display for CustomSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::GitHub(repository) => repository.as_str(),
            Self::Sparkle(address) => address.as_str(),
        })
    }
}

impl FromStr for CustomSource {
    type Err = InvalidSource;

    /// Recognises what the user means by its form.
    fn from_str(text: &str) -> Result<Self, InvalidSource> {
        let text = text.trim();
        if !text.contains("://") {
            let path = GITHUB_HOSTS
                .iter()
                .find_map(|host| text.strip_prefix(host)?.strip_prefix('/'))
                .unwrap_or(text);
            let project = path.trim_end_matches('/').to_owned();
            return Repository::try_from(project).map(Self::GitHub);
        }
        let address = FeedAddress::try_from(text.to_owned())?;
        match github_project(address.as_str()) {
            Some(repository) => Ok(Self::GitHub(repository)),
            None => Ok(Self::Sparkle(address)),
        }
    }
}

/// Feeds can be stored on GitHub as well, so not every address there means
/// the project.
fn github_project(address: &str) -> Option<Repository> {
    let url = Url::parse(address).ok()?;
    if !GITHUB_HOSTS.contains(&url.host_str()?) {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let is_feed = segments.last()?.to_lowercase().ends_with(".xml");
    match segments.as_slice() {
        [owner, project] => Repository::new(owner, project),
        [owner, project, page, ..] if GITHUB_PAGES.contains(page) && !is_feed => {
            Repository::new(owner, project)
        }
        _ => None,
    }
}

#[derive(Debug, Error)]
pub enum CustomSourcesError {
    #[error("{}", tr!("Own sources not accessible: {}", "Eigene Quellen nicht zugänglich: {}", .0))]
    Io(#[from] io::Error),
    #[error("{}", tr!("Own sources not readable: {}", "Eigene Quellen nicht lesbar: {}", .0))]
    Read(#[from] toml::de::Error),
    #[error("{}", tr!("Own sources could not be saved: {}", "Eigene Quellen nicht speicherbar: {}", .0))]
    Write(#[from] toml::ser::Error),
}

/// Sources by bundle ID. They have a file of their own, because older versions
/// of YaUMM reject settings that they do not know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CustomSources(BTreeMap<String, CustomSource>);

impl CustomSources {
    /// A missing file means that no source has been assigned yet.
    pub fn load(file: &Path) -> Result<Self, CustomSourcesError> {
        match fs::read_to_string(file) {
            Ok(text) => Ok(toml::from_str(&text)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, file: &Path) -> Result<(), CustomSourcesError> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(fs::write(file, toml::to_string_pretty(self)?)?)
    }

    /// The choice of the user comes before the source that YaUMM brings along.
    pub fn get(&self, bundle_id: &str) -> Option<CustomSource> {
        self.0
            .get(bundle_id)
            .cloned()
            .or_else(|| (bundle_id == OWN_BUNDLE_ID).then(CustomSource::own))
    }

    pub fn set(&mut self, bundle_id: &str, source: CustomSource) {
        self.0.insert(bundle_id.to_owned(), source);
    }

    /// Returns whether there was something to remove.
    pub fn remove(&mut self, bundle_id: &str) -> bool {
        self.0.remove(bundle_id).is_some()
    }

    /// What the user assigned, sorted by bundle ID.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &CustomSource)> {
        self.0.iter().map(|(id, source)| (id.as_str(), source))
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn parse(text: &str) -> Result<CustomSource, InvalidSource> {
        text.parse()
    }

    #[test]
    fn projects_are_recognised_in_every_spelling() {
        for text in [
            "sandschm/YaUMM",
            " sandschm/YaUMM/ ",
            "github.com/sandschm/YaUMM",
            "https://github.com/sandschm/YaUMM",
            "https://github.com/sandschm/YaUMM.git",
            "https://www.github.com/sandschm/YaUMM/",
            "https://github.com/sandschm/YaUMM/releases/latest",
        ] {
            assert_eq!(parse(text), Ok(CustomSource::own()), "{text}");
        }
    }

    #[test]
    fn other_addresses_are_feeds() {
        for text in [
            "https://iterm2.com/appcasts/final_modern.xml",
            "https://github.com/a/b/releases/latest/download/appcast.xml",
            "https://github.com/a/b/raw/main/appcast.xml",
            "https://raw.githubusercontent.com/a/b/main/appcast.xml",
        ] {
            let source = parse(text).unwrap();
            assert!(matches!(source, CustomSource::Sparkle(_)), "{text}");
            assert_eq!(parse(&source.to_string()), Ok(source), "{text}");
        }
    }

    #[test]
    fn unusable_input_is_refused() {
        assert_eq!(
            parse("http://x.example/a.xml"),
            Err(InvalidSource::NotSecure)
        );
        for text in [
            "",
            "VLC",
            "a/b/c",
            "a/..",
            "a/b?x=1",
            "a b/c",
            "/b",
            "file:///etc/x",
            "https://",
        ] {
            assert_eq!(parse(text), Err(InvalidSource::Unknown), "{text}");
        }
    }

    #[test]
    fn sources_survive_saving() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("new/sources.toml");
        let mut sources = CustomSources::load(&file).unwrap();
        assert_eq!(sources, CustomSources::default());
        sources.set("x.demo", parse("a/b").unwrap());
        sources.set("x.feed", parse("https://x.example/a.xml").unwrap());
        sources.save(&file).unwrap();
        assert_eq!(CustomSources::load(&file).unwrap(), sources);
        assert!(sources.remove("x.demo"));
        assert!(!sources.remove("x.demo"));
        assert_eq!(sources.get("x.demo"), None);
    }

    #[test]
    fn edited_files_are_checked_as_well() {
        for text in ["github = \"a/../b\"", "sparkle = \"http://x.example\""] {
            let folder = TempDir::new().unwrap();
            let file = folder.path().join("sources.toml");
            fs::write(&file, format!("[\"x.demo\"]\n{text}")).unwrap();
            assert!(CustomSources::load(&file).is_err(), "{text}");
        }
    }

    #[test]
    fn yaumm_has_a_source_that_can_be_changed() {
        let mut sources = CustomSources::default();
        assert_eq!(sources.get(OWN_BUNDLE_ID), Some(CustomSource::own()));
        sources.set(OWN_BUNDLE_ID, parse("fork/YaUMM").unwrap());
        assert_eq!(sources.get(OWN_BUNDLE_ID), parse("fork/YaUMM").ok());
        sources.remove(OWN_BUNDLE_ID);
        assert_eq!(sources.get(OWN_BUNDLE_ID), Some(CustomSource::own()));
    }
}

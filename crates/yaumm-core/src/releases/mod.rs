//! Finds the newest release of an app at the source that the user assigned.

mod github;
mod notes;
mod sparkle;
mod text;

use std::sync::Arc;

use thiserror::Error;

use crate::checksum::Checksum;
use crate::custom::CustomSource;
use crate::http::{HttpError, TextFetcher};
use crate::tr;

pub use notes::{ReleaseNotes, ReleaseNotesFinder, has_release_notes};
pub use text::Block;

#[derive(Debug, Error)]
pub enum ReleaseError {
    #[error(transparent)]
    Http(HttpError),
    #[error("{}", tr!("GitHub does not answer any more requests for now, please try again in an hour", "GitHub beantwortet gerade keine weiteren Anfragen, bitte in einer Stunde erneut versuchen"))]
    TooManyRequests,
    #[error("{}", tr!("Unexpected answer: {}", "Unerwartete Antwort: {}", .0))]
    InvalidResponse(String),
    #[error("{}", tr!("No suitable release found there", "Dort ist keine passende Version zu finden"))]
    NoRelease,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The version to show.
    pub version: String,
    /// What Sparkle compares with the build number of the app.
    pub build: Option<String>,
    pub package: Result<Package, PackageProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub url: String,
    pub checksum: Option<Checksum>,
}

/// Why a release cannot be downloaded.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PackageProblem {
    #[error("{}", tr!("This release has no package for this Mac", "Diese Version enthält kein Paket für diesen Mac"))]
    Missing,
    #[error("{}", tr!("This release has several packages for this Mac: {}", "Diese Version enthält mehrere Pakete für diesen Mac: {}", .0.join(", ")))]
    Ambiguous(Vec<String>),
}

pub struct ReleaseFinder {
    fetcher: Arc<dyn TextFetcher>,
    processor: String,
    system: String,
}

impl ReleaseFinder {
    /// `processor` is Rust's name for it, e.g. `aarch64`, and `system` the
    /// version of macOS, e.g. `27.3`.
    pub fn new(
        fetcher: Arc<dyn TextFetcher>,
        processor: impl Into<String>,
        system: impl Into<String>,
    ) -> Self {
        Self {
            fetcher,
            processor: processor.into(),
            system: system.into(),
        }
    }

    pub fn newest(&self, source: &CustomSource) -> Result<Release, ReleaseError> {
        match source {
            CustomSource::GitHub(repository) => {
                let answer = self.fetcher.fetch(&github::address(repository));
                let json = answer.map_err(github::explain)?;
                github::parse(&json, &self.processor)
            }
            CustomSource::Sparkle(address) => {
                let xml = self
                    .fetcher
                    .fetch(address.as_str())
                    .map_err(ReleaseError::Http)?;
                sparkle::parse(&xml, address.as_str(), &self.system)
            }
        }
    }
}

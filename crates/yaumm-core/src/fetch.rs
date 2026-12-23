//! Loads updates and decides whether they can be trusted.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::check::{CheckEntry, SourceKind};
use crate::download::{ByteSource, DownloadError, DownloadRequest, Downloader, Progress};
use crate::gog::GogError;
use crate::http::HttpError;
use crate::signature::{SignatureError, SignatureVerdict, SignatureVerifier};
use crate::tr;

/// Files that must not be installed end up here.
const REJECTED_FOLDER: &str = "rejected";

#[derive(Debug, Error)]
pub enum FetchError {
    #[error("{0}")]
    NotAvailable(String),
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error(transparent)]
    Gog(#[from] GogError),
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error(transparent)]
    Signature(#[from] SignatureError),
    #[error("{}", tr!("File access failed: {}", "Dateizugriff fehlgeschlagen: {}", .0))]
    Io(#[from] io::Error),
}

/// Knows where the files of an update are.
pub trait DownloadLocator {
    fn locate(&self, entry: &CheckEntry) -> Result<Vec<DownloadRequest>, FetchError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Unchanged according to the checksum or signed by the same publisher.
    Verified,
    /// Nothing speaks against the file, but nothing proves its origin either.
    Unverified,
    /// Must not be installed.
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedFile {
    pub path: PathBuf,
    pub has_checksum: bool,
    pub signature: SignatureVerdict,
}

impl FetchedFile {
    pub fn trust(&self) -> Trust {
        match &self.signature {
            SignatureVerdict::Rejected { .. } => Trust::Rejected,
            SignatureVerdict::Expected { .. } => Trust::Verified,
            _ if self.has_checksum => Trust::Verified,
            _ => Trust::Unverified,
        }
    }
}

pub struct UpdateFetcher<S, V> {
    downloader: Downloader<S>,
    verifier: V,
    locators: HashMap<SourceKind, Box<dyn DownloadLocator>>,
}

impl<S: ByteSource, V: SignatureVerifier> UpdateFetcher<S, V> {
    pub fn new(downloader: Downloader<S>, verifier: V) -> Self {
        Self {
            downloader,
            verifier,
            locators: HashMap::new(),
        }
    }

    #[must_use]
    pub fn with_locator(
        mut self,
        kind: SourceKind,
        locator: impl DownloadLocator + 'static,
    ) -> Self {
        self.locators.insert(kind, Box::new(locator));
        self
    }

    pub fn supports(&self, kind: SourceKind) -> bool {
        self.locators.contains_key(&kind)
    }

    /// Loads all files that belong to `entry`.
    pub fn fetch(
        &self,
        entry: &CheckEntry,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<Vec<FetchedFile>, FetchError> {
        let locator = self.locators.get(&entry.source).ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "{}: downloading to the folder is not possible",
                "{}: ein Download in den Ordner ist nicht möglich",
                entry.source
            ))
        })?;
        locator
            .locate(entry)?
            .iter()
            .map(|request| self.fetch_file(request, on_progress))
            .collect()
    }

    fn fetch_file(
        &self,
        request: &DownloadRequest,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<FetchedFile, FetchError> {
        let path = self.downloader.fetch(request, on_progress)?;
        mark_as_downloaded(&path)?;
        let signature = self.verifier.verify(&path, &request.publisher)?;
        let file = FetchedFile {
            path,
            has_checksum: request.checksum.is_some(),
            signature,
        };
        if file.trust() == Trust::Rejected {
            let path = self.set_aside(&file.path)?;
            return Ok(FetchedFile { path, ..file });
        }
        Ok(file)
    }

    fn set_aside(&self, file: &Path) -> io::Result<PathBuf> {
        let folder = self.downloader.directory().join(REJECTED_FOLDER);
        fs::create_dir_all(&folder)?;
        let target = folder.join(file.file_name().unwrap_or_default());
        fs::rename(file, &target)?;
        Ok(target)
    }
}

/// Sets the same mark as a browser, so that macOS checks the file again when
/// the user opens it by hand.
fn mark_as_downloaded(file: &Path) -> io::Result<()> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let status = Command::new("/usr/bin/xattr")
        .args(["-w", "com.apple.quarantine"])
        .arg(format!("0081;{seconds:x};YaUMM;"))
        .arg(file)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(tr!(
            "Quarantine mark could not be set",
            "Quarantäne-Merkmal nicht setzbar"
        )))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use tempfile::TempDir;

    use super::*;
    use crate::check::UpdateStatus;
    use crate::download::{FileName, OpenedStream};
    use crate::signature::Publisher;

    struct FixedSource;

    impl ByteSource for FixedSource {
        fn open(&self, _url: &str, _offset: u64) -> Result<OpenedStream, DownloadError> {
            Ok(OpenedStream {
                reader: Box::new(Cursor::new(b"PK\x03\x04".to_vec())),
                offset: 0,
                remaining: None,
            })
        }
    }

    struct FixedVerifier(SignatureVerdict);

    impl SignatureVerifier for FixedVerifier {
        fn verify(&self, _: &Path, _: &Publisher) -> Result<SignatureVerdict, SignatureError> {
            Ok(self.0.clone())
        }
    }

    struct FixedLocator;

    impl DownloadLocator for FixedLocator {
        fn locate(&self, _: &CheckEntry) -> Result<Vec<DownloadRequest>, FetchError> {
            Ok(vec![DownloadRequest {
                url: "https://x.example/a".to_owned(),
                file_name: FileName::Stem("Demo-1".to_owned()),
                folder: "apps",
                checksum: None,
                publisher: Publisher::Unknown,
            }])
        }
    }

    fn entry(source: SourceKind) -> CheckEntry {
        CheckEntry {
            name: "Demo".to_owned(),
            source,
            package: None,
            path: None,
            installed: None,
            status: UpdateStatus::UpToDate,
        }
    }

    fn fetch(folder: &TempDir, verdict: SignatureVerdict) -> FetchedFile {
        UpdateFetcher::new(
            Downloader::new(FixedSource, folder.path()),
            FixedVerifier(verdict),
        )
        .with_locator(SourceKind::Catalog, FixedLocator)
        .fetch(&entry(SourceKind::Catalog), &mut |_| {})
        .unwrap()
        .remove(0)
    }

    #[test]
    fn rejected_files_are_set_aside() {
        let folder = TempDir::new().unwrap();
        let file = fetch(
            &folder,
            SignatureVerdict::Rejected {
                reason: "fremd".to_owned(),
            },
        );
        assert_eq!(file.trust(), Trust::Rejected);
        assert_eq!(file.path, folder.path().join("rejected/Demo-1.zip"));
        assert!(!folder.path().join("apps/Demo-1.zip").exists());
    }

    #[test]
    fn without_any_proof_a_file_is_unverified_and_marked() {
        let folder = TempDir::new().unwrap();
        let file = fetch(
            &folder,
            SignatureVerdict::Signed {
                team: "AAAAAAAAAA".to_owned(),
            },
        );
        assert_eq!(file.trust(), Trust::Unverified);
        let mark = Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(&file.path)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&mark.stdout).contains("YaUMM"));
    }

    #[test]
    fn unsupported_sources_are_explained() {
        let folder = TempDir::new().unwrap();
        let fetcher = UpdateFetcher::new(
            Downloader::new(FixedSource, folder.path()),
            FixedVerifier(SignatureVerdict::Expected {
                team: String::new(),
            }),
        );
        assert!(!fetcher.supports(SourceKind::AppStore));
        let error = fetcher
            .fetch(&entry(SourceKind::AppStore), &mut |_| {})
            .unwrap_err();
        assert!(error.to_string().starts_with("App Store"));
    }
}

//! Resumable downloads with integrity checks.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::Client;
use reqwest::header::RANGE;
use thiserror::Error;
use url::Url;

use crate::checksum::Checksum;
use crate::package::PackageFormat;
use crate::signature::Publisher;
use crate::tr;

const BUFFER_SIZE: usize = 256 * 1024;
/// Applies to every single read, not to the whole download.
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
const USER_AGENT: &str = concat!("yaumm/", env!("CARGO_PKG_VERSION"));
const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("{}", tr!("Download failed: {}", "Download fehlgeschlagen: {}", .0))]
    Http(reqwest::Error),
    #[error("{}", tr!("Connection lost: {}", "Verbindung abgebrochen: {}", .0))]
    Interrupted(io::Error),
    #[error("{}", tr!("File access failed: {}", "Dateizugriff fehlgeschlagen: {}", .0))]
    Io(#[from] io::Error),
    #[error("{}", tr!("The checksum does not match, the file was discarded", "Die Prüfsumme stimmt nicht, die Datei wurde verworfen"))]
    ChecksumMismatch,
    #[error("{}", tr!("The server did not deliver an installation package", "Der Server hat kein Installationspaket geliefert"))]
    UnknownFormat,
}

impl DownloadError {
    fn is_temporary(&self) -> bool {
        match self {
            Self::Http(error) => !error
                .status()
                .is_some_and(|status| status.is_client_error()),
            Self::Interrupted(_) => true,
            Self::Io(_) | Self::ChecksumMismatch | Self::UnknownFormat => false,
        }
    }
}

impl From<reqwest::Error> for DownloadError {
    /// Download links can be personal, so they stay out of error messages.
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error.without_url())
    }
}

/// How the finished file is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileName {
    /// The extension is derived from the content.
    Stem(String),
    Complete(String),
}

impl FileName {
    fn text(&self) -> &str {
        match self {
            Self::Stem(text) | Self::Complete(text) => text,
        }
    }
}

/// A file to load, together with everything needed to trust it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRequest {
    pub url: String,
    pub file_name: FileName,
    /// Folder below the download directory.
    pub folder: &'static str,
    pub checksum: Option<Checksum>,
    pub publisher: Publisher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub received: u64,
    pub total: Option<u64>,
}

/// An opened download, positioned at `offset`.
pub struct OpenedStream {
    pub reader: Box<dyn Read>,
    /// Zero if the server ignored the requested position.
    pub offset: u64,
    /// Bytes still to come.
    pub remaining: Option<u64>,
}

pub trait ByteSource {
    fn open(&self, url: &str, offset: u64) -> Result<OpenedStream, DownloadError>;
}

#[derive(Debug, Clone)]
pub struct HttpSource {
    http: Client,
}

impl HttpSource {
    pub fn new() -> Result<Self, DownloadError> {
        let http = Client::builder()
            .https_only(true)
            .user_agent(USER_AGENT)
            // Archives must arrive exactly as published.
            .no_gzip()
            .timeout(STALL_TIMEOUT)
            .build()?;
        Ok(Self { http })
    }
}

impl ByteSource for HttpSource {
    fn open(&self, url: &str, offset: u64) -> Result<OpenedStream, DownloadError> {
        let request = self.http.get(url);
        let request = if offset > 0 {
            request.header(RANGE, format!("bytes={offset}-"))
        } else {
            request
        };
        let response = request.send()?.error_for_status()?;
        let is_partial = response.status() == StatusCode::PARTIAL_CONTENT;
        Ok(OpenedStream {
            offset: if is_partial { offset } else { 0 },
            remaining: response.content_length(),
            reader: Box::new(response),
        })
    }
}

/// Loads files into a folder. Incomplete files carry the suffix `.part`.
#[derive(Debug)]
pub struct Downloader<S> {
    source: S,
    directory: PathBuf,
}

impl<S: ByteSource> Downloader<S> {
    pub fn new(source: S, directory: impl Into<PathBuf>) -> Self {
        Self {
            source,
            directory: directory.into(),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Returns the finished file. A file that is already there is reused.
    pub fn fetch(
        &self,
        request: &DownloadRequest,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf, DownloadError> {
        let folder = self.directory.join(request.folder);
        fs::create_dir_all(&folder)?;
        if let Some(existing) = existing_file(&folder, &request.file_name)
            && matches_checksum(request, &existing)?
        {
            return Ok(existing);
        }

        let partial = folder.join(format!("{}.part", request.file_name.text()));
        self.transfer_with_retries(request, &partial, on_progress)?;
        if !matches_checksum(request, &partial)? {
            fs::remove_file(&partial)?;
            return Err(DownloadError::ChecksumMismatch);
        }
        let name = match &request.file_name {
            FileName::Complete(name) => name.clone(),
            FileName::Stem(stem) => match PackageFormat::detect(&partial)? {
                Some(format) => format!("{stem}.{}", format.extension()),
                None => {
                    fs::remove_file(&partial)?;
                    return Err(DownloadError::UnknownFormat);
                }
            },
        };
        let target = folder.join(name);
        fs::rename(&partial, &target)?;
        Ok(target)
    }

    fn transfer_with_retries(
        &self,
        request: &DownloadRequest,
        partial: &Path,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<(), DownloadError> {
        let mut attempt = 1;
        loop {
            // Without a checksum a resumed file could not be verified.
            let present = match request.checksum {
                Some(_) => fs::metadata(partial).map_or(0, |metadata| metadata.len()),
                None => 0,
            };
            match self.transfer(&request.url, partial, present, on_progress) {
                Err(error) if error.is_temporary() && attempt < MAX_ATTEMPTS => attempt += 1,
                // The file was already complete, so there is nothing to resume.
                Err(DownloadError::Http(error))
                    if present > 0 && error.status() == Some(StatusCode::RANGE_NOT_SATISFIABLE) =>
                {
                    return Ok(());
                }
                result => return result,
            }
        }
    }

    fn transfer(
        &self,
        url: &str,
        partial: &Path,
        present: u64,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<(), DownloadError> {
        let mut stream = self.source.open(url, present)?;
        let total = stream.remaining.map(|bytes| bytes + stream.offset);
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(stream.offset == 0)
            .append(stream.offset > 0)
            .open(partial)?;
        let mut received = stream.offset;
        let mut buffer = vec![0; BUFFER_SIZE];
        loop {
            let count = stream
                .reader
                .read(&mut buffer)
                .map_err(DownloadError::Interrupted)?;
            if count == 0 {
                return Ok(file.sync_all()?);
            }
            file.write_all(&buffer[..count])?;
            received += count as u64;
            on_progress(Progress { received, total });
        }
    }
}

fn matches_checksum(request: &DownloadRequest, file: &Path) -> io::Result<bool> {
    match &request.checksum {
        Some(checksum) => checksum.matches(file),
        None => Ok(true),
    }
}

fn existing_file(folder: &Path, name: &FileName) -> Option<PathBuf> {
    match name {
        FileName::Complete(name) => Some(folder.join(name)).filter(|path| path.is_file()),
        FileName::Stem(stem) => PackageFormat::ALL
            .iter()
            .map(|format| folder.join(format!("{stem}.{}", format.extension())))
            .find(|path| path.is_file()),
    }
}

/// Reduces a text to characters that are safe in a file name.
pub fn safe_name(text: &str) -> String {
    text.trim_start_matches('.')
        .chars()
        .map(|c| match c {
            '.' | '-' | '_' | '(' | ')' | '+' => c,
            _ if c.is_alphanumeric() => c,
            _ => '_',
        })
        .collect()
}

/// Uses the last path segment of an address.
pub fn file_name_of(address: &str) -> Option<String> {
    let url = Url::parse(address).ok()?;
    let segment = url.path_segments()?.next_back()?;
    let name = safe_name(&segment.replace("%20", "_"));
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::Cursor;

    use tempfile::TempDir;

    use super::*;
    use crate::checksum::Algorithm;

    const CONTENT: &[u8] = b"PK\x03\x04 hello world";

    /// Serves `CONTENT` and interrupts the first `failures` transfers.
    struct FakeSource {
        pub content: &'static [u8],
        pub supports_resume: bool,
        pub failures: RefCell<u32>,
        pub requested: RefCell<Vec<u64>>,
    }

    impl FakeSource {
        fn new(content: &'static [u8]) -> Self {
            Self {
                content,
                supports_resume: true,
                failures: RefCell::new(0),
                requested: RefCell::default(),
            }
        }
    }

    /// Delivers a few bytes and then fails like a lost connection.
    struct Interrupted(Cursor<Vec<u8>>);

    impl Read for Interrupted {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            match self.0.read(buffer)? {
                0 => Err(io::Error::from(io::ErrorKind::ConnectionReset)),
                count => Ok(count),
            }
        }
    }

    impl ByteSource for &FakeSource {
        fn open(&self, _url: &str, offset: u64) -> Result<OpenedStream, DownloadError> {
            self.requested.borrow_mut().push(offset);
            let offset = if self.supports_resume { offset } else { 0 };
            let rest = &self.content[usize::try_from(offset).unwrap()..];
            let mut failures = self.failures.borrow_mut();
            let reader: Box<dyn Read> = if *failures > 0 {
                *failures -= 1;
                Box::new(Interrupted(Cursor::new(rest[..4].to_vec())))
            } else {
                Box::new(Cursor::new(rest.to_vec()))
            };
            Ok(OpenedStream {
                reader,
                offset,
                remaining: Some(rest.len() as u64),
            })
        }
    }

    fn md5_of(content: &[u8]) -> Checksum {
        use md5::Digest;
        let hex: String = md5::Md5::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Checksum::parse(Algorithm::Md5, &hex).unwrap()
    }

    fn request(checksum: Option<Checksum>) -> DownloadRequest {
        DownloadRequest {
            url: "https://cdn.example/get.php?token=abc".to_owned(),
            file_name: FileName::Stem("Demo-1.0".to_owned()),
            folder: "apps",
            checksum,
            publisher: Publisher::Unknown,
        }
    }

    fn files(folder: &TempDir) -> Vec<String> {
        fs::read_dir(folder.path().join("apps"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn complete_download_gets_its_real_extension() {
        let folder = TempDir::new().unwrap();
        let source = FakeSource::new(CONTENT);
        let mut last = None;
        let path = Downloader::new(&source, folder.path())
            .fetch(&request(Some(md5_of(CONTENT))), &mut |progress| {
                last = Some(progress);
            })
            .unwrap();
        assert_eq!(path, folder.path().join("apps/Demo-1.0.zip"));
        assert_eq!(fs::read(path).unwrap(), CONTENT);
        let size = CONTENT.len() as u64;
        let expected = Progress {
            received: size,
            total: Some(size),
        };
        assert_eq!(last, Some(expected));
        assert_eq!(files(&folder), ["Demo-1.0.zip"]);
    }

    #[test]
    fn interrupted_download_is_resumed_only_with_a_checksum() {
        for (checksum, supports_resume, requested) in [
            (Some(md5_of(CONTENT)), true, [0, 4, 8]),
            (Some(md5_of(CONTENT)), false, [0, 4, 4]),
            (None, true, [0, 0, 0]),
        ] {
            let folder = TempDir::new().unwrap();
            let source = FakeSource {
                supports_resume,
                failures: RefCell::new(2),
                ..FakeSource::new(CONTENT)
            };
            let path = Downloader::new(&source, folder.path())
                .fetch(&request(checksum), &mut |_| {})
                .unwrap();
            assert_eq!(fs::read(path).unwrap(), CONTENT);
            assert_eq!(*source.requested.borrow(), requested);
        }
    }

    #[test]
    fn endless_interruptions_are_reported_and_keep_the_progress() {
        let folder = TempDir::new().unwrap();
        let source = FakeSource {
            failures: RefCell::new(9),
            ..FakeSource::new(CONTENT)
        };
        let result = Downloader::new(&source, folder.path())
            .fetch(&request(Some(md5_of(CONTENT))), &mut |_| {});
        assert!(matches!(result, Err(DownloadError::Interrupted(_))));
        assert_eq!(files(&folder), ["Demo-1.0.part"]);
    }

    #[test]
    fn existing_file_is_reused_unless_it_is_damaged() {
        let folder = TempDir::new().unwrap();
        let source = FakeSource::new(CONTENT);
        let downloader = Downloader::new(&source, folder.path());
        let request = request(Some(md5_of(CONTENT)));
        let path = downloader.fetch(&request, &mut |_| {}).unwrap();
        downloader.fetch(&request, &mut |_| {}).unwrap();
        assert_eq!(source.requested.borrow().len(), 1);
        fs::write(&path, "damaged").unwrap();
        downloader.fetch(&request, &mut |_| {}).unwrap();
        assert_eq!(source.requested.borrow().len(), 2);
        assert_eq!(fs::read(&path).unwrap(), CONTENT);
    }

    #[test]
    fn wrong_checksum_and_web_pages_leave_no_file_behind() {
        let folder = TempDir::new().unwrap();
        let source = FakeSource::new(CONTENT);
        let result = Downloader::new(&source, folder.path())
            .fetch(&request(Some(md5_of(b"other"))), &mut |_| {});
        assert!(matches!(result, Err(DownloadError::ChecksumMismatch)));
        let page = FakeSource::new(b"<html>Please log in</html>");
        let result = Downloader::new(&page, folder.path()).fetch(&request(None), &mut |_| {});
        assert!(matches!(result, Err(DownloadError::UnknownFormat)));
        assert!(files(&folder).is_empty());
    }

    #[test]
    fn file_names_cannot_leave_the_folder() {
        assert_eq!(
            file_name_of("https://x.example/a/my%20game.pkg").as_deref(),
            Some("my_game.pkg")
        );
        assert_eq!(
            file_name_of("https://x.example/a/..%2F..%2Fevil").as_deref(),
            Some("_2F.._2Fevil")
        );
        assert_eq!(file_name_of("https://x.example/"), None);
        assert_eq!(safe_name("../The Dig®"), "_The_Dig_");
    }
}

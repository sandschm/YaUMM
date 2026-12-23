//! Java, Maven and other tools managed by SDKMAN.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::check::{CheckEntry, CheckError, PackageSource, SourceKind, UpdateStatus};
use crate::http::TextFetcher;
use crate::version::Version;

const API_URL: &str = "https://api.sdkman.io/2/candidates";
const JAVA: &str = "java";

pub struct SdkmanSource {
    fetcher: Arc<dyn TextFetcher>,
    directory: PathBuf,
}

/// Versions of the same line replace each other, e.g. Java 21 from Amazon.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Line {
    major: u64,
    vendor: Option<String>,
}

#[derive(Debug, Clone)]
struct Release {
    identifier: String,
    version: Version,
}

impl SdkmanSource {
    pub fn new(fetcher: Arc<dyn TextFetcher>, directory: impl Into<PathBuf>) -> Self {
        Self {
            fetcher,
            directory: directory.into(),
        }
    }

    fn check_candidate(
        &self,
        candidate: &str,
        platform: &str,
        installed: &[String],
    ) -> Result<Vec<CheckEntry>, CheckError> {
        let url = format!("{API_URL}/{candidate}/{platform}/versions/all");
        let answer = self.fetcher.fetch(&url)?;
        let available: Vec<String> = answer.split(',').map(|id| id.trim().to_owned()).collect();
        let entries = newest_per_line(candidate, installed)
            .into_iter()
            .map(|(line, installed)| {
                let newest = newest_offer(candidate, &line, &installed, &available);
                let wanted = newest.as_ref().unwrap_or(&installed);
                CheckEntry {
                    name: match &line.vendor {
                        Some(vendor) => format!("{candidate} {} ({vendor})", line.major),
                        None => format!("{candidate} {}", line.major),
                    },
                    source: SourceKind::Sdkman,
                    package: Some(format!("{candidate}/{}", wanted.identifier)),
                    path: Some(
                        self.directory
                            .join("candidates")
                            .join(candidate)
                            .join(&installed.identifier),
                    ),
                    status: newest.map_or(UpdateStatus::Discontinued, |newest| {
                        UpdateStatus::from_versions(
                            &installed.version,
                            None,
                            &newest.version,
                            &newest.identifier,
                        )
                    }),
                    installed: Some(installed.identifier),
                }
            })
            .collect();
        Ok(entries)
    }
}

impl PackageSource for SdkmanSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Sdkman
    }

    fn check(&self) -> Result<Vec<CheckEntry>, CheckError> {
        let Ok(platform) = fs::read_to_string(self.directory.join("var/platform")) else {
            return Ok(Vec::new());
        };
        let candidates = self.directory.join("candidates");
        let mut entries = Vec::new();
        for candidate in installed_folders(&candidates) {
            let installed = installed_folders(&candidates.join(&candidate));
            if !installed.is_empty() {
                entries.extend(self.check_candidate(&candidate, platform.trim(), &installed)?);
            }
        }
        Ok(entries)
    }
}

/// Links are skipped: `current` and versions that the user added by hand.
fn installed_folders(folder: &Path) -> Vec<String> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

fn line_and_release(candidate: &str, identifier: &str) -> Option<(Line, Release)> {
    let version = Version::parse(identifier)?;
    let vendor = (candidate == JAVA)
        .then(|| {
            identifier
                .rsplit_once('-')
                .map(|(_, vendor)| vendor.to_owned())
        })
        .flatten();
    let line = Line {
        major: version.major(),
        vendor,
    };
    let release = Release {
        identifier: identifier.to_owned(),
        version,
    };
    Some((line, release))
}

fn newest_per_line(candidate: &str, identifiers: &[String]) -> BTreeMap<Line, Release> {
    let mut lines: BTreeMap<Line, Release> = BTreeMap::new();
    for (line, release) in identifiers
        .iter()
        .filter_map(|identifier| line_and_release(candidate, identifier))
    {
        match lines.get(&line) {
            Some(known) if known.version >= release.version => {}
            _ => {
                lines.insert(line, release);
            }
        }
    }
    lines
}

/// The newest version of a line. Previews only count for those who already
/// use one.
fn newest_offer(
    candidate: &str,
    line: &Line,
    installed: &Release,
    available: &[String],
) -> Option<Release> {
    let accepts = |identifier: &&String| {
        installed.version.is_pre_release()
            || Version::parse(identifier).is_some_and(|version| !version.is_pre_release())
    };
    let offered: Vec<String> = available.iter().filter(accepts).cloned().collect();
    newest_per_line(candidate, &offered).remove(line)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;
    use crate::sources::testing::FakeFetcher;

    #[test]
    fn each_line_is_checked_on_its_own() {
        let folder = TempDir::new().unwrap();
        let java = folder.path().join("candidates/java");
        for version in ["21.0.6-amzn", "23.0.2-amzn", "25-amzn", "25.0.5.1.2-amzn"] {
            fs::create_dir_all(java.join(version)).unwrap();
        }
        symlink(java.join("25-amzn"), java.join("current")).unwrap();
        fs::create_dir_all(folder.path().join("candidates/maven/3.9.9")).unwrap();
        fs::create_dir_all(folder.path().join("candidates/ant")).unwrap();
        fs::create_dir_all(folder.path().join("var")).unwrap();
        fs::write(folder.path().join("var/platform"), "darwinarm64\n").unwrap();
        let fetcher = FakeFetcher(vec![
            (
                "java/darwinarm64/versions/all",
                "21.0.13.1.2-amzn,21.0.14-tem,25.0.5.1.2-amzn,27.0.1.1.4-amzn",
            ),
            (
                "maven/darwinarm64/versions/all",
                "3.9.9,3.9.16,3.10.3,3.11.0-rc-1,4.0.0-rc-7",
            ),
        ]);

        let mut entries = SdkmanSource::new(Arc::new(fetcher), folder.path())
            .check()
            .unwrap();
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let outdated = |latest: &str| UpdateStatus::Outdated {
            latest: latest.to_owned(),
            major: false,
        };
        let result: Vec<_> = entries
            .into_iter()
            .map(|entry| (entry.name, entry.status))
            .collect();
        assert_eq!(
            result,
            [
                ("java 21 (amzn)".to_owned(), outdated("21.0.13.1.2-amzn")),
                ("java 23 (amzn)".to_owned(), UpdateStatus::Discontinued),
                ("java 25 (amzn)".to_owned(), UpdateStatus::UpToDate),
                ("maven 3".to_owned(), outdated("3.10.3")),
            ]
        );
    }
}

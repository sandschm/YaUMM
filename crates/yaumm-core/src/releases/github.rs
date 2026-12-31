//! Releases of projects on GitHub.

use std::cmp::Reverse;
use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Package, PackageProblem, Release, ReleaseError, ReleaseNotes, text};
use crate::checksum::{Algorithm, Checksum};
use crate::custom::Repository;
use crate::http::HttpError;

/// Files that can be opened, the most common one for apps first.
const EXTENSIONS: [&str; 6] = [".dmg", ".zip", ".tar.gz", ".tar.xz", ".tar.bz2", ".pkg"];
/// These only exist on a Mac, whatever else the name says.
const MAC_EXTENSIONS: [&str; 2] = [".dmg", ".pkg"];
const MAC_WORDS: [&str; 5] = ["mac", "macos", "osx", "darwin", "apple"];
const OTHER_SYSTEMS: [&str; 11] = [
    "linux", "windows", "win", "win32", "win64", "ubuntu", "debian", "fedora", "android", "ios",
    "freebsd",
];
/// Published next to the app, but not the app itself.
const OTHER_CONTENT: [&str; 6] = ["source", "src", "dsym", "dsyms", "symbols", "debug"];
const ARM_WORDS: [&str; 5] = ["arm64", "aarch64", "arm", "silicon", "arm64e"];
const INTEL_WORDS: [&str; 5] = ["x86", "x64", "amd64", "intel", "x8664"];

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
    /// The notes in Markdown.
    body: Option<String>,
    html_url: Option<String>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// Missing for files from before the middle of 2025.
    digest: Option<String>,
}

/// GitHub leaves out drafts and previews here.
pub(super) fn address(repository: &Repository) -> String {
    let project = repository.as_str();
    format!("https://api.github.com/repos/{project}/releases/latest")
}

/// `tag` has to be encoded as in an address.
pub(super) fn address_of(repository: &Repository, tag: &str) -> String {
    let project = repository.as_str();
    format!("https://api.github.com/repos/{project}/releases/tags/{tag}")
}

pub(super) fn explain(error: HttpError) -> ReleaseError {
    match error.status() {
        Some(404) => ReleaseError::NoRelease,
        Some(403 | 429) => ReleaseError::TooManyRequests,
        _ => ReleaseError::Http(error),
    }
}

pub(super) fn parse(json: &str, processor: &str) -> Result<Release, ReleaseError> {
    let answer = read(json)?;
    let package = choose(&answer.assets, processor).map(|asset| Package {
        url: asset.browser_download_url.clone(),
        checksum: asset
            .digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix("sha256:"))
            .and_then(|hex| Checksum::parse(Algorithm::Sha256, hex)),
    });
    Ok(Release {
        version: version_in(&answer.tag_name).to_owned(),
        build: None,
        package,
    })
}

pub(super) fn notes(json: &str) -> Result<ReleaseNotes, ReleaseError> {
    let answer = read(json)?;
    Ok(ReleaseNotes {
        version: version_in(&answer.tag_name).to_owned(),
        blocks: text::from_markdown(&answer.body.unwrap_or_default()),
        page: answer.html_url.filter(|page| page.starts_with("https://")),
    })
}

fn read(json: &str) -> Result<Answer, ReleaseError> {
    serde_json::from_str(json).map_err(|error| ReleaseError::InvalidResponse(error.to_string()))
}

/// Drops what projects put in front: `v1.0`, `release-1.0` and `Demo_1.0`.
fn version_in(tag: &str) -> &str {
    let mut rest = tag;
    while let Some((start, end)) = rest.split_once(['-', '_', '/', ' '])
        && !start.contains(|c: char| c.is_ascii_digit())
    {
        rest = end;
    }
    let number = rest.trim_start_matches(['v', 'V']);
    if number.starts_with(|c: char| c.is_ascii_digit()) {
        number
    } else {
        rest
    }
}

fn choose<'a>(assets: &'a [Asset], processor: &str) -> Result<&'a Asset, PackageProblem> {
    let rated: Vec<_> = assets
        .iter()
        .filter_map(|asset| Some((rate(&asset.name, processor)?, asset)))
        .collect();
    let best = rated.iter().map(|(rating, _)| rating).max();
    let candidates: Vec<&Asset> = rated
        .iter()
        .filter(|(rating, _)| Some(rating) == best)
        .map(|(_, asset)| *asset)
        .collect();
    match candidates.as_slice() {
        [] => Err(PackageProblem::Missing),
        [only] => Ok(only),
        several => plain_one(several).ok_or_else(|| {
            let names = several.iter().map(|asset| asset.name.clone()).collect();
            PackageProblem::Ambiguous(names)
        }),
    }
}

/// How well a file fits this Mac. The higher, the better.
type Rating = (bool, u8, Reverse<usize>);

fn rate(name: &str, processor: &str) -> Option<Rating> {
    let name = name.to_lowercase();
    let format = EXTENSIONS.iter().position(|end| name.ends_with(end))?;
    let words = words(&name);
    let has = |known: &[&str]| known.iter().any(|word| words.contains(*word));
    if has(&OTHER_CONTENT) {
        return None;
    }
    let is_for_mac = MAC_EXTENSIONS.iter().any(|end| name.ends_with(end)) || has(&MAC_WORDS);
    // An archive without a hint is the app in projects that only exist for the
    // Mac. Tarballs without one contain the source code or belong to Linux.
    if !is_for_mac && (has(&OTHER_SYSTEMS) || !name.ends_with(".zip")) {
        return None;
    }
    let is_arm_mac = processor == "aarch64";
    let processor = match (has(&ARM_WORDS), has(&INTEL_WORDS)) {
        (true, true) | (false, false) => 1,
        (true, false) if is_arm_mac => 2,
        (true, false) => return None,
        // Runs through Rosetta.
        (false, true) if is_arm_mac => 0,
        (false, true) => 2,
    };
    Some((is_for_mac, processor, Reverse(format)))
}

/// Variants have additional words in their name: `Demo-lite.dmg`.
fn plain_one<'a>(assets: &[&'a Asset]) -> Option<&'a Asset> {
    let named: Vec<_> = assets
        .iter()
        .map(|asset| (words(&asset.name.to_lowercase()), *asset))
        .collect();
    let (_, plain) = named
        .iter()
        .find(|(own, _)| named.iter().all(|(other, _)| own.is_subset(other)))?;
    Some(plain)
}

fn words(name: &str) -> BTreeSet<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(names: &[&str], processor: &str) -> Result<String, PackageProblem> {
        let assets: Vec<Asset> = names
            .iter()
            .map(|name| Asset {
                name: (*name).to_owned(),
                browser_download_url: String::new(),
                digest: None,
            })
            .collect();
        choose(&assets, processor).map(|asset| asset.name.clone())
    }

    #[test]
    fn the_right_file_is_found_in_real_releases() {
        for (names, arm, intel) in [
            (
                &[
                    "qbittorrent-5.3.2.dmg",
                    "qbittorrent-5.3.2.dmg.asc",
                    "qbittorrent-5.3.2.tar.xz",
                    "qbittorrent-5.3.2_lt12.dmg",
                    "qbittorrent-5.3.2_x86_64.AppImage",
                    "qbittorrent_5.3.2_x64_setup.exe",
                ][..],
                "qbittorrent-5.3.2.dmg",
                "qbittorrent-5.3.2.dmg",
            ),
            (
                &[
                    "podman-desktop-1.31.0-arm64.dmg",
                    "podman-desktop-1.31.0-arm64.dmg.blockmap",
                    "podman-desktop-1.31.0-arm64.tar.gz",
                    "podman-desktop-1.31.0-arm64.zip",
                    "podman-desktop-1.31.0-universal.dmg",
                    "podman-desktop-1.31.0-x64.dmg",
                    "podman-desktop-airgap-1.31.0-arm64.dmg",
                ],
                "podman-desktop-1.31.0-arm64.dmg",
                "podman-desktop-1.31.0-x64.dmg",
            ),
            (
                &[
                    "Pearcleaner-arm.zip",
                    "Pearcleaner-intel.zip",
                    "Pearcleaner.dmg",
                ],
                "Pearcleaner.dmg",
                "Pearcleaner.dmg",
            ),
            (
                &["OpenEmu_2.4.1-experimental.zip", "OpenEmu_2.4.1.zip"],
                "OpenEmu_2.4.1.zip",
                "OpenEmu_2.4.1.zip",
            ),
            (
                &["demo-linux.zip", "demo-darwin-x86_64.tar.gz", "demo.zip"],
                "demo-darwin-x86_64.tar.gz",
                "demo-darwin-x86_64.tar.gz",
            ),
        ] {
            assert_eq!(chosen(names, "aarch64").as_deref(), Ok(arm));
            assert_eq!(chosen(names, "x86_64").as_deref(), Ok(intel));
        }
    }

    #[test]
    fn files_are_not_guessed() {
        let missing = Err(PackageProblem::Missing);
        assert_eq!(chosen(&[], "aarch64"), missing);
        assert_eq!(
            chosen(&["a.exe", "a-win.zip", "a.tar.gz"], "aarch64"),
            missing
        );
        assert_eq!(chosen(&["demo-macos-dSYM.zip"], "aarch64"), missing);
        assert_eq!(chosen(&["demo-arm64.dmg"], "x86_64"), missing);
        assert!(matches!(
            chosen(&["Reader.dmg", "Writer.dmg"], "aarch64"),
            Err(PackageProblem::Ambiguous(names)) if names.len() == 2
        ));
    }

    #[test]
    fn versions_are_found_in_tags() {
        for (tag, version) in [
            ("v0.99.0", "0.99.0"),
            ("release-5.3.2", "5.3.2"),
            ("VeraCrypt_1.26.31", "1.26.31"),
            ("desktop/v2.0-beta1", "2.0-beta1"),
            ("1.2.9", "1.2.9"),
            ("nightly", "nightly"),
        ] {
            assert_eq!(version_in(tag), version);
        }
    }

    #[test]
    fn published_checksum_is_used() {
        let hash = "a".repeat(64);
        let json = format!(
            r#"{{"tag_name":"v2.0","assets":[{{"name":"Demo.dmg",
            "browser_download_url":"https://x.example/Demo.dmg","digest":"sha256:{hash}"}}]}}"#
        );
        let release = parse(&json, "aarch64").unwrap();
        let package = release.package.unwrap();
        assert_eq!(package.url, "https://x.example/Demo.dmg");
        assert_eq!(package.checksum, Checksum::parse(Algorithm::Sha256, &hash));
        assert!(parse("<html>", "aarch64").is_err());
    }
}

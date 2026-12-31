//! Checks who published a downloaded file, using Apple's code signatures.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

use thiserror::Error;

use crate::inventory;
use crate::package::{self, OpenedPackage, PackageFormat};
use crate::tr;

/// Only certificates that Apple issued for distribution outside its store.
/// Everything a stranger can create without Apple fails here.
const DEVELOPER_ID: &str = "anchor apple generic \
    and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
    and certificate leaf[field.1.2.840.113635.100.6.1.13] exists";
const GATEKEEPER_ATTEMPTS: u32 = 3;
const GATEKEEPER_PAUSE: Duration = Duration::from_secs(1);
const INSTALLER_STATUS: &str =
    "Status: signed by a developer certificate issued by Apple for distribution";
const INSTALLER_CERTIFICATE: &str = "1. Developer ID Installer:";

/// Who is expected to have signed a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Publisher {
    /// The one who signed this installed app or program.
    SameAs(PathBuf),
    /// A known team ID.
    Team(&'static str),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureVerdict {
    /// Signed by the expected publisher.
    Expected { team: String },
    /// Properly signed, but there is nothing to compare it with.
    Signed { team: String },
    /// Nothing can be said about the publisher.
    NotComparable { reason: String },
    /// Signed by someone else, damaged or no longer signed at all.
    Rejected { reason: String },
}

impl SignatureVerdict {
    fn rejected(reason: impl Into<String>) -> Self {
        Self::Rejected {
            reason: reason.into(),
        }
    }

    fn not_comparable(reason: impl Into<String>) -> Self {
        Self::NotComparable {
            reason: reason.into(),
        }
    }
}

#[derive(Debug, Error)]
#[error("{}", tr!("Signature could not be checked: {}", "Signatur nicht prüfbar: {}", .0))]
pub struct SignatureError(#[from] io::Error);

pub trait SignatureVerifier {
    fn verify(
        &self,
        file: &Path,
        publisher: &Publisher,
    ) -> Result<SignatureVerdict, SignatureError>;
}

/// Uses the tools that come with macOS.
#[derive(Debug, Default)]
pub struct AppleVerifier;

impl SignatureVerifier for AppleVerifier {
    fn verify(
        &self,
        file: &Path,
        publisher: &Publisher,
    ) -> Result<SignatureVerdict, SignatureError> {
        let expected_team = match publisher {
            Publisher::SameAs(path) => code_team(path)?,
            Publisher::Team(team) => Some((*team).to_owned()),
            Publisher::Unknown => None,
        };
        let signers = match signers(file, publisher)? {
            Content::Signable(signers) => signers,
            Content::LicenseRequired => {
                return Ok(SignatureVerdict::not_comparable(tr!(
                    "Only opens after agreeing to a license",
                    "Öffnet sich erst nach Zustimmung zu einer Lizenz"
                )));
            }
            Content::Unreadable => {
                return Ok(SignatureVerdict::rejected(tr!(
                    "The package cannot be opened",
                    "Das Paket lässt sich nicht öffnen"
                )));
            }
        };
        Ok(judge(expected_team, signers))
    }
}

enum Content {
    /// The team of every relevant part, or `None` for parts without a valid
    /// Developer ID signature.
    Signable(Vec<Option<String>>),
    LicenseRequired,
    Unreadable,
}

fn judge(expected_team: Option<String>, signers: Vec<Option<String>>) -> SignatureVerdict {
    let Some(first) = signers.first() else {
        return SignatureVerdict::not_comparable(tr!(
            "Contains nothing that could be signed",
            "Enthält nichts, das signiert sein könnte"
        ));
    };
    match expected_team {
        Some(expected) => {
            if let Some(other) = signers.iter().find(|team| team.as_ref() != Some(&expected)) {
                let found = other
                    .clone()
                    .unwrap_or_else(|| tr!("no valid signature", "keine gültige Signatur"));
                SignatureVerdict::rejected(tr!(
                    "Expected {expected}, found: {found}",
                    "Erwartet {expected}, gefunden: {found}"
                ))
            } else {
                SignatureVerdict::Expected { team: expected }
            }
        }
        None => match first {
            Some(team) if signers.iter().all(|other| other == first) => {
                SignatureVerdict::Signed { team: team.clone() }
            }
            _ => SignatureVerdict::not_comparable(tr!(
                "No valid Apple signature",
                "Keine gültige Apple-Signatur"
            )),
        },
    }
}

fn signers(file: &Path, publisher: &Publisher) -> io::Result<Content> {
    let Some(format) = PackageFormat::detect(file)? else {
        return Ok(Content::Signable(Vec::new()));
    };
    if format == PackageFormat::Installer {
        return Ok(Content::Signable(vec![installer_team(file)?]));
    }
    let Ok(package) = OpenedPackage::open(file, format) else {
        let needs_license = format == PackageFormat::DiskImage && package::asks_for_license(file);
        return Ok(if needs_license {
            Content::LicenseRequired
        } else {
            Content::Unreadable
        });
    };
    let teams: io::Result<Vec<_>> = match relevant_part(&package, publisher) {
        Part::Bundles(paths) => paths.iter().map(|path| valid_team(path)).collect(),
        Part::Installers(paths) => paths.iter().map(|path| installer_team(path)).collect(),
    };
    teams.map(Content::Signable)
}

enum Part {
    Bundles(Vec<PathBuf>),
    Installers(Vec<PathBuf>),
}

/// Picks what would be installed: the known app, then an installer, then any
/// app. Images may contain additional helpers, e.g. an uninstaller.
fn relevant_part(package: &OpenedPackage, publisher: &Publisher) -> Part {
    let apps = package.find_by_extension("app");
    if let Publisher::SameAs(installed) = publisher
        && let Some(bundle_id) = inventory::bundle_id(installed)
    {
        let same: Vec<PathBuf> = apps
            .iter()
            .filter(|path| inventory::bundle_id(path).as_ref() == Some(&bundle_id))
            .cloned()
            .collect();
        if !same.is_empty() {
            return Part::Bundles(same);
        }
    }
    let installers = package.find_by_extension("pkg");
    if !installers.is_empty() {
        return Part::Installers(installers);
    }
    if apps.is_empty() {
        Part::Bundles(package.find_by_extension("jdk"))
    } else {
        Part::Bundles(apps)
    }
}

/// Returns the team only if the signature is intact and issued by Apple.
pub(crate) fn valid_team(path: &Path) -> io::Result<Option<String>> {
    let Some(team) = code_team(path)? else {
        return Ok(None);
    };
    let requirement = format!("={DEVELOPER_ID} and certificate leaf[subject.OU] = \"{team}\"");
    // A plain "--strict" also rejects Finder attributes, which disk images of
    // Chrome and others contain. macOS itself accepts them.
    let arguments = [
        "--verify",
        "--deep",
        "--strict=symlinks",
        "-R",
        &requirement,
    ];
    let output = codesign(&arguments, path)?;
    Ok(output.status.success().then_some(team))
}

/// Asks Gatekeeper, which also knows whether Apple notarised or revoked an app.
/// Its first answer for a new app can be wrong while it is still looking up
/// the notarisation, so a refusal has to be repeated to count.
pub(crate) fn is_accepted_by_gatekeeper(app: &Path) -> io::Result<bool> {
    for attempt in 0..GATEKEEPER_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(GATEKEEPER_PAUSE);
        }
        let output = Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(app)
            .output()?;
        if output.status.success() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Reads the team ID that the signature claims.
fn code_team(path: &Path) -> io::Result<Option<String>> {
    let output = codesign(&["-dv"], path)?;
    Ok(team_identifier(&String::from_utf8_lossy(&output.stderr)))
}

/// The name in the signature of an installed app, for display only: it does
/// not tell whether the signature is intact.
pub fn publisher_name(app: &Path) -> Option<String> {
    let output = codesign(&["-dvv"], app).ok()?;
    publisher_in(&String::from_utf8_lossy(&output.stderr))
}

fn publisher_in(codesign_output: &str) -> Option<String> {
    let certificate = codesign_output
        .lines()
        .find_map(|line| line.strip_prefix("Authority="))?;
    match certificate {
        "Software Signing" | "macOS Software Signing" => Some("Apple".to_owned()),
        "Apple Mac OS Application Signing" => Some("App Store".to_owned()),
        _ => {
            let (_, name) = certificate.split_once(": ")?;
            let name = name.rsplit_once(" (").map_or(name, |(name, _)| name);
            Some(name.to_owned())
        }
    }
}

fn codesign(arguments: &[&str], path: &Path) -> io::Result<Output> {
    Command::new("/usr/bin/codesign")
        .args(arguments)
        .arg(path)
        .output()
}

fn installer_team(path: &Path) -> io::Result<Option<String>> {
    let output = Command::new("/usr/sbin/pkgutil")
        .arg("--check-signature")
        .arg(path)
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(output
        .status
        .success()
        .then(|| installer_team_identifier(&text))
        .flatten())
}

fn team_identifier(codesign_output: &str) -> Option<String> {
    codesign_output
        .lines()
        .find_map(|line| line.strip_prefix("TeamIdentifier="))
        .filter(|team| is_team_id(team))
        .map(str::to_owned)
}

fn installer_team_identifier(pkgutil_output: &str) -> Option<String> {
    let lines = || pkgutil_output.lines().map(str::trim);
    if !lines().any(|line| line == INSTALLER_STATUS) {
        return None;
    }
    let certificate = lines().find(|line| line.starts_with(INSTALLER_CERTIFICATE))?;
    let team = certificate.strip_suffix(')')?.rsplit_once('(')?.1;
    is_team_id(team).then(|| team.to_owned())
}

/// Also keeps foreign text out of the requirement passed to `codesign`.
fn is_team_id(text: &str) -> bool {
    text.len() == 10 && text.chars().all(|c| c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    const TEAM: &str = "AAAAAAAAAA";

    fn team(name: &str) -> Option<String> {
        Some(name.to_owned())
    }

    #[test]
    fn publisher_is_named_like_in_the_certificate() {
        for (certificate, name) in [
            (
                "Developer ID Application: Demo (X) Ltd (AAAAAAAAAA)",
                Some("Demo (X) Ltd"),
            ),
            ("macOS Software Signing", Some("Apple")),
            ("Apple Mac OS Application Signing", Some("App Store")),
            ("Something else", None),
        ] {
            let output = format!("Identifier=x\nAuthority={certificate}\nAuthority=Apple Root CA");
            assert_eq!(publisher_in(&output).as_deref(), name, "{certificate}");
        }
        assert_eq!(publisher_in("Signature=adhoc"), None);
    }

    #[test]
    fn every_part_must_come_from_the_expected_team() {
        let expected = SignatureVerdict::Expected {
            team: TEAM.to_owned(),
        };
        assert_eq!(judge(team(TEAM), vec![team(TEAM), team(TEAM)]), expected);
        for signers in [
            vec![team("BBBBBBBBBB")],
            vec![None],
            vec![team(TEAM), None],
            vec![team(TEAM), team("BBBBBBBBBB")],
        ] {
            let verdict = judge(team(TEAM), signers);
            assert!(matches!(verdict, SignatureVerdict::Rejected { .. }));
        }
    }

    #[test]
    fn unknown_publishers_are_never_called_expected() {
        assert!(matches!(
            judge(None, vec![team(TEAM)]),
            SignatureVerdict::Signed { .. }
        ));
        for signers in [vec![], vec![None], vec![team(TEAM), None]] {
            assert!(matches!(
                judge(None, signers),
                SignatureVerdict::NotComparable { .. }
            ));
        }
    }

    #[test]
    fn team_ids_are_read_from_the_tools() {
        assert_eq!(
            team_identifier("Identifier=x\nTeamIdentifier=75GAHG3SZQ\n"),
            team("75GAHG3SZQ")
        );
        assert_eq!(team_identifier("TeamIdentifier=not set"), None);
        let valid = "Package \"a.pkg\":\n   Status: signed by a developer certificate issued by Apple for distribution\n   Certificate Chain:\n    1. Developer ID Installer: GOG Sp. z o.o. (9WS36Q8886)\n    2. Developer ID Certification Authority\n";
        assert_eq!(installer_team_identifier(valid), team("9WS36Q8886"));
        let untrusted = valid.replace("issued by Apple for distribution", "(untrusted)");
        assert_eq!(installer_team_identifier(&untrusted), None);
    }

    /// Signs with an ad-hoc signature, which anyone can create.
    #[test]
    fn self_made_signatures_do_not_count() {
        let folder = TempDir::new().unwrap();
        let app = folder.path().join("in/Fake.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::copy("/usr/bin/true", app.join("Contents/MacOS/Fake")).unwrap();
        fs::write(
            app.join("Contents/Info.plist"),
            r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>x.fake</string><key>CFBundleExecutable</key><string>Fake</string></dict></plist>"#,
        )
        .unwrap();
        let signed = codesign(&["--force", "-s", "-"], &app).unwrap();
        assert!(signed.status.success());
        let archive = folder.path().join("fake.zip");
        let zipped = Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .args([&app, &archive])
            .status()
            .unwrap();
        assert!(zipped.success());

        let verdict = AppleVerifier
            .verify(&archive, &Publisher::Team(TEAM))
            .unwrap();
        assert!(matches!(verdict, SignatureVerdict::Rejected { .. }));
        let verdict = AppleVerifier.verify(&archive, &Publisher::Unknown).unwrap();
        assert!(matches!(verdict, SignatureVerdict::NotComparable { .. }));
    }
}

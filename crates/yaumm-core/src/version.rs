//! Comparison of version numbers as they occur in the wild.

use std::cmp::Ordering;

const PRE_RELEASE_LABELS: [&str; 9] = [
    "a", "alpha", "b", "beta", "dev", "eap", "m", "preview", "rc",
];
/// Words that carry no information about the order of versions.
const NOISE: [&str; 2] = ["stable", "release"];
/// Smaller numbers may match by accident: 1.2 with build 1 is not 1.2.1.
/// Offering an update twice is better than hiding one.
const MIN_BUILD_NUMBER: u64 = 10;
/// The same for the end of a longer build: TestFlight 4.4.0 with build 692.1
/// is not 4.4.1.
const MIN_BUILD_ENDING: u64 = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreRelease {
    label: String,
    number: u64,
}

/// A version reduced to its comparable parts, e.g. `2.0-beta64`.
#[derive(Debug, Clone)]
pub struct Version {
    release: Vec<u64>,
    pre_release: Option<PreRelease>,
}

impl Version {
    /// Reads the first version number in `text`. Everything after a comma is
    /// ignored because Homebrew appends internal data there.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.split(',').next()?;
        let word = version_word(text)?;
        let mut version = Self {
            release: Vec::new(),
            pre_release: None,
        };
        for token in word.split(['.', '-', '_', '+']) {
            if !version.accept(token) {
                break;
            }
        }
        (!version.release.is_empty()).then_some(version)
    }

    pub fn major(&self) -> u64 {
        self.release.first().copied().unwrap_or_default()
    }

    pub fn is_pre_release(&self) -> bool {
        self.pre_release.is_some()
    }

    /// Keeps only the first `count` components.
    #[must_use]
    pub fn truncated(mut self, count: usize) -> Self {
        self.release.truncate(count);
        self
    }

    /// Drops the first `count` components.
    #[must_use]
    pub fn without_leading(mut self, count: usize) -> Self {
        self.release.drain(..count.min(self.release.len()));
        self
    }

    /// Decides whether `latest` is an update for this installed version.
    ///
    /// Some publishers add the build number to the version, others keep it
    /// separate. `build` helps to recognise both spellings as the same release.
    pub fn is_outdated(&self, build: Option<&Version>, latest: &Version) -> bool {
        if latest <= self {
            return false;
        }
        !build.is_some_and(|build| self.is_completed_by(build, latest))
    }

    fn is_completed_by(&self, build: &Version, latest: &Version) -> bool {
        if self.is_same_release_as(build, latest) {
            return true;
        }
        let own = self.significant();
        let Some(extra) = latest.significant().strip_prefix(own) else {
            return false;
        };
        // Same release, so only the pre-release differs: beta64 and beta68.
        if extra.is_empty() {
            return false;
        }
        // In 6.14.0.2915 the zero belongs to the release, not to the build.
        let start = extra.iter().position(|number| *number != 0).unwrap_or(0);
        let extra = &extra[start..];
        let is_build_number = match (extra, build.release.as_slice()) {
            ([number], [build]) => number == build && *number >= MIN_BUILD_NUMBER,
            ([number], [.., ending]) => number == ending && *number >= MIN_BUILD_ENDING,
            _ => false,
        };
        // Seen at OneDrive: 26.228.1122 with build 26228.1122.0003.
        let continues_build = own.last().is_some_and(|last| {
            let tail: Vec<u64> = [&[*last], extra].concat();
            build.significant().ends_with(&tail)
        });
        let is_full_version = build.significant().starts_with(own) && build >= latest;
        is_build_number || continues_build || is_full_version
    }

    /// Seen at Microsoft: 16.118.1 with build 16.118.26121929. Both count
    /// differently after the release, so only the build can be compared.
    fn is_same_release_as(&self, build: &Version, latest: &Version) -> bool {
        let ([major, minor, _], [.., own], [.., newest]) = (
            self.release.as_slice(),
            build.release.as_slice(),
            latest.release.as_slice(),
        ) else {
            return false;
        };
        let release = [*major, *minor];
        let has_long_build = |version: &Version, ending: u64| {
            version.release.len() == 3
                && version.release.starts_with(&release)
                && ending >= MIN_BUILD_ENDING
        };
        has_long_build(build, *own) && has_long_build(latest, *newest) && build >= latest
    }

    /// Takes over one token and reports whether reading may continue.
    fn accept(&mut self, token: &str) -> bool {
        if token.is_empty() || NOISE.contains(&token.to_lowercase().as_str()) {
            return true;
        }
        if let Ok(number) = token.parse::<u64>() {
            match &mut self.pre_release {
                None => self.release.push(number),
                Some(pre_release) if pre_release.number == 0 => pre_release.number = number,
                Some(_) => {}
            }
            return true;
        }
        if let Some((number, pre_release)) = split_pre_release(token) {
            self.release.extend(number);
            self.pre_release = Some(pre_release);
            return true;
        }
        // Prefixes such as "WRS-" may precede the number, hashes follow it.
        self.release.is_empty()
    }

    fn significant(&self) -> &[u64] {
        let end = self
            .release
            .iter()
            .rposition(|number| *number != 0)
            .map_or(0, |index| index + 1);
        &self.release[..end]
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.significant().cmp(other.significant()).then_with(|| {
            match (&self.pre_release, &other.pre_release) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(own), Some(other)) => {
                    (&own.label, own.number).cmp(&(&other.label, other.number))
                }
            }
        })
    }
}

/// Prefers a word like `2026.1.4` over the `4` in "Quail 4 2026.1.4".
fn version_word(text: &str) -> Option<&str> {
    let words = || {
        text.split_whitespace()
            .map(|word| word.trim_start_matches(['v', 'V', '(']))
    };
    let starts_with_digit = |word: &&str| word.starts_with(|c: char| c.is_ascii_digit());
    words()
        .find(|word| starts_with_digit(word) && word.contains('.'))
        .or_else(|| words().find(starts_with_digit))
        .or_else(|| words().find(|word| word.contains(|c: char| c.is_ascii_digit())))
}

/// Splits tokens such as `beta64`, `rc` or `0b7`.
fn split_pre_release(token: &str) -> Option<(Option<u64>, PreRelease)> {
    let label_start = token.find(|c: char| !c.is_ascii_digit())?;
    let (number, rest) = token.split_at(label_start);
    let label_end = rest
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(rest.len());
    let (label, counter) = rest.split_at(label_end);
    let label = label.to_lowercase();
    let is_valid =
        PRE_RELEASE_LABELS.contains(&label.as_str()) && counter.chars().all(|c| c.is_ascii_digit());
    is_valid.then(|| {
        let number = number.parse().ok();
        let counter = counter.parse().unwrap_or_default();
        (
            number,
            PreRelease {
                label,
                number: counter,
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outdated(installed: &str, build: &str, latest: &str) -> bool {
        Version::parse(installed).unwrap().is_outdated(
            Version::parse(build).as_ref(),
            &Version::parse(latest).unwrap(),
        )
    }

    #[test]
    fn newer_versions_are_recognised() {
        for (installed, build, latest) in [
            ("0.11.0", "0.11.0", "0.23.2"),
            ("9.9.4", "", "9.10.0"),
            ("26.3", "26.3.0.39832", "26.3.1"),
            ("3.6.5", "3.6.5", "4.0.1-53be01da"),
            ("2.0-beta64", "2.0-beta64", "2.0-beta68"),
            ("2.0-beta64", "2.0-beta64", "2.0"),
            ("v2.0.12", "", "2.1.0"),
            ("6.12.5", "2673", "6.12.5.2915"),
            ("27.0.1", "58670", "27.1.0-58756"),
            ("02.08.02.61", "", "02.09.02.65"),
            ("1.2", "1", "1.2.1"),
            ("4.4.0", "692.1", "4.4.1"),
            ("2.1.13", "84", "2.1.13.85"),
            ("16.118.1", "16.118.26121439", "16.118.26121929"),
            ("16.118.1", "16.118.26121929", "16.119.27010512"),
            ("1.2.3", "1.2.30", "1.2.4"),
            ("21.0.6-amzn", "", "21.0.13.1.2-amzn"),
            (
                "0.2026.08.26.17.59.stable_01",
                "",
                "0.2026.08.26.17.59.stable_02",
            ),
        ] {
            assert!(
                outdated(installed, build, latest),
                "{installed} -> {latest}"
            );
        }
    }

    #[test]
    fn equal_or_older_versions_are_not_updates() {
        for (installed, build, latest) in [
            ("26.3", "26.3.0.39832", "26.3.0"),
            ("2.0.43", "2.0.43", "2.0.43.0,3042d0ff-9f8a"),
            ("26.228.1122", "26228.1122.0003", "26.228.1122.0003"),
            ("6.14.0", "2915", "6.14.0.2915"),
            ("27.1.0", "58756", "27.1.0-58756"),
            ("2.1.13", "85", "2.1.13.85"),
            ("16.118", "16.118.26121439", "16.118.26121439"),
            ("16.118.1", "16.118.26121929", "16.118.26121929"),
            ("16.118.1", "16.118.26121929", "16.118.26121439"),
            ("3.10.1.90348", "", "3.10.1,90348"),
            ("3.7.11", "", "3.7.11beta1"),
            ("160.0", "", "159.0.8154.113"),
            ("0.2026.08.26.17.59.01", "", "0.2026.08.26.17.59.stable_01"),
        ] {
            assert!(
                !outdated(installed, build, latest),
                "{installed} -> {latest}"
            );
        }
    }

    #[test]
    fn numbers_are_found_inside_product_names() {
        let version = |text| Version::parse(text).unwrap().release;
        assert_eq!(version("Quail 4 2026.1.4"), [2026, 1, 4]);
        assert_eq!(version("EAP WRS-243.22562.371"), [243, 22562, 371]);
        assert_eq!(version("2024.3 EAP"), [2024, 3]);
        assert!(Version::parse("").is_none());
        assert!(Version::parse("unbekannt").is_none());
    }

    #[test]
    fn components_can_be_cut_on_both_sides() {
        let version = Version::parse("159.1.101.68").unwrap();
        assert_eq!(version.clone().without_leading(1).release, [1, 101, 68]);
        assert_eq!(version.truncated(2).release, [159, 1]);
    }

    #[test]
    fn release_candidates_keep_their_counter() {
        let older = Version::parse("4.0.0-rc-4").unwrap();
        let newer = Version::parse("4.0.0-rc-7").unwrap();
        assert!(older.is_pre_release());
        assert!(older < newer);
    }
}

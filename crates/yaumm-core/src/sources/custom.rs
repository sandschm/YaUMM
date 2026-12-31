//! Apps whose source was assigned by the user.

use std::sync::Arc;
use std::thread;

use crate::check::{AppSource, CheckError, Reason, SourceKind, UpdateStatus};
use crate::custom::CustomSources;
use crate::inventory::InstalledApp;
use crate::releases::{PackageProblem, Release, ReleaseError, ReleaseFinder};
use crate::version::Version;

pub struct ReleaseSource {
    finder: Arc<ReleaseFinder>,
    sources: CustomSources,
}

impl ReleaseSource {
    pub fn new(finder: Arc<ReleaseFinder>, sources: CustomSources) -> Self {
        Self { finder, sources }
    }

    /// Every app has its own server, so one failure says nothing about others.
    fn status(&self, app: &InstalledApp) -> UpdateStatus {
        let Some(source) = self.sources.get(&app.bundle_id) else {
            return UpdateStatus::unknown(Reason::NoSource);
        };
        match self.finder.newest(&source) {
            Ok(release) => compare(app, &release),
            Err(ReleaseError::NoRelease) => UpdateStatus::unknown(Reason::NoRelease),
            Err(_) => UpdateStatus::unknown(Reason::SourceUnreachable),
        }
    }
}

fn compare(app: &InstalledApp, release: &Release) -> UpdateStatus {
    let parse = |text: &Option<String>| text.as_deref().and_then(Version::parse);
    let status = match (parse(&app.build), parse(&release.build)) {
        // Sparkle only looks at the build number, and some publishers do not
        // change anything else.
        (Some(installed), Some(newest)) if newest <= installed => UpdateStatus::UpToDate,
        (Some(_), Some(_)) => {
            let major = |text: Option<&str>| text.and_then(Version::parse).map(|v| v.major());
            UpdateStatus::Outdated {
                latest: release.version.clone(),
                major: major(app.display_version()) != major(Some(&release.version)),
            }
        }
        _ => UpdateStatus::compare(
            app.display_version(),
            app.build.as_deref(),
            &release.version,
        ),
    };
    let is_missing = release.package == Err(PackageProblem::Missing);
    if is_missing && matches!(status, UpdateStatus::Outdated { .. }) {
        return UpdateStatus::unknown(Reason::NoPackageForThisMac);
    }
    status
}

impl AppSource for ReleaseSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Custom
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        self.sources.get(&app.bundle_id).is_some()
    }

    fn package(&self, app: &InstalledApp) -> Option<String> {
        self.sources
            .get(&app.bundle_id)
            .map(|source| source.to_string())
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        Ok(thread::scope(|scope| {
            let checks: Vec<_> = apps
                .iter()
                .map(|app| scope.spawn(|| self.status(app)))
                .collect();
            checks
                .into_iter()
                .map(|check| {
                    check
                        .join()
                        .unwrap_or(UpdateStatus::unknown(Reason::SourceUnreachable))
                })
                .collect()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom::OWN_BUNDLE_ID;
    use crate::sources::testing::{FakeFetcher, app};

    const DEMO: &str = r#"{"tag_name":"v2.1","assets":[{"name":"Demo.dmg","browser_download_url":"https://x.example/Demo.dmg","digest":null}]}"#;
    const FEED: &str = r#"<rss><item><sparkle:version>200</sparkle:version>
        <sparkle:shortVersionString>2.0</sparkle:shortVersionString><enclosure url="a.zip"/></item></rss>"#;

    fn source() -> ReleaseSource {
        let fetcher = FakeFetcher(vec![
            ("a/demo", DEMO),
            ("a/linux", r#"{"tag_name":"v3.0","assets":[]}"#),
            ("feed.xml", FEED),
        ]);
        let mut sources = CustomSources::default();
        for (id, text) in [
            ("x.demo", "a/demo"),
            ("x.linux", "a/linux"),
            ("x.feed", "https://x.example/feed.xml"),
            ("x.broken", "a/broken"),
        ] {
            sources.set(id, text.parse().unwrap());
        }
        let finder = ReleaseFinder::new(Arc::new(fetcher), "aarch64", "27.3");
        ReleaseSource::new(Arc::new(finder), sources)
    }

    fn outdated(latest: &str, major: bool) -> UpdateStatus {
        UpdateStatus::Outdated {
            latest: latest.to_owned(),
            major,
        }
    }

    #[test]
    fn apps_are_compared_with_their_own_source() {
        let unknown = UpdateStatus::unknown;
        for (id, version, build, expected) in [
            ("x.demo", "2.0", "5", outdated("2.1", false)),
            ("x.demo", "1.9", "", outdated("2.1", true)),
            ("x.demo", "2.1", "", UpdateStatus::UpToDate),
            ("x.linux", "2.0", "", unknown(Reason::NoPackageForThisMac)),
            ("x.linux", "3.0", "", UpdateStatus::UpToDate),
            ("x.feed", "2.0", "199", outdated("2.0", false)),
            ("x.feed", "2.0", "200", UpdateStatus::UpToDate),
            ("x.feed", "1.0", "", outdated("2.0", true)),
            ("x.broken", "1.0", "", unknown(Reason::SourceUnreachable)),
        ] {
            let app = app("Demo.app", id, version, build);
            let statuses = source().check(&[&app]).unwrap();
            assert_eq!(statuses, [expected], "{id} {version} ({build})");
        }
    }

    #[test]
    fn only_assigned_apps_and_yaumm_are_claimed() {
        let source = source();
        let yaumm = app("YaUMM.app", OWN_BUNDLE_ID, "0.99.0", "");
        assert!(source.claims(&yaumm));
        assert_eq!(source.package(&yaumm).as_deref(), Some("sandschm/YaUMM"));
        assert!(!source.claims(&app("VLC.app", "org.videolan.vlc", "3", "")));
        assert!(!source.claims(&app("Broken.app", "", "", "")));
    }
}

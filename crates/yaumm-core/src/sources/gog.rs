//! GOG games. Checking for updates works without a login.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use serde::Deserialize;

use crate::check::{AppSource, CheckError, Reason, SourceKind, UpdateStatus};
use crate::http::TextFetcher;
use crate::inventory::InstalledApp;
use crate::tr;

const DEFAULT_LANGUAGE: &str = "en";
const BUILDS_URL: &str = "https://content-system.gog.com/products";

pub struct GogSource {
    fetcher: Arc<dyn TextFetcher>,
}

impl GogSource {
    pub fn new(fetcher: Arc<dyn TextFetcher>) -> Self {
        Self { fetcher }
    }

    fn status(&self, app: &InstalledApp) -> Result<UpdateStatus, CheckError> {
        let Some(game) = installed_game(&app.path) else {
            return Ok(UpdateStatus::unknown(Reason::GogGameUnreadable));
        };
        let Some(installed_build) = game.build_id else {
            return Ok(UpdateStatus::unknown(Reason::GogGameWithoutBuild));
        };
        let url = format!("{BUILDS_URL}/{}/os/osx/builds?generation=2", game.game_id);
        let builds: Builds = serde_json::from_str(&self.fetcher.fetch(&url)?)?;
        // GOG lists the newest build first.
        Ok(match builds.items.into_iter().next() {
            Some(newest) if newest.build_id == installed_build => UpdateStatus::UpToDate,
            Some(newest) => UpdateStatus::Outdated {
                latest: newest
                    .version_name
                    .filter(|name| !name.is_empty())
                    .unwrap_or(newest.build_id),
                major: false,
            },
            None => UpdateStatus::unknown(Reason::GogWithoutMacBuild),
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Game {
    game_id: String,
    build_id: Option<String>,
    #[serde(default)]
    languages: Vec<String>,
}

#[derive(Deserialize)]
struct Builds {
    items: Vec<Build>,
}

#[derive(Deserialize)]
struct Build {
    build_id: String,
    version_name: Option<String>,
}

/// Finds the description inside the app or, for games with several apps, in
/// the folder that contains them.
fn game_file(app: &Path) -> Option<PathBuf> {
    [Some(app), app.parent()]
        .into_iter()
        .flatten()
        .filter_map(|folder| fs::read_dir(folder.join("Contents/Resources")).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .find(|path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default();
            name.trim_start_matches('.').starts_with("goggame-") && name.ends_with(".info")
        })
}

fn installed_game(app: &Path) -> Option<Game> {
    let json = fs::read_to_string(game_file(app)?).ok()?;
    serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()
}

impl AppSource for GogSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Gog
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        game_file(&app.path).is_some()
    }

    fn package(&self, app: &InstalledApp) -> Option<String> {
        let game = installed_game(&app.path)?;
        let language = game.languages.first().map_or(DEFAULT_LANGUAGE, |language| {
            language.split('-').next().unwrap_or(language)
        });
        Some(format!("{}/{language}", game.game_id))
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        thread::scope(|scope| {
            let requests: Vec<_> = apps
                .iter()
                .map(|app| scope.spawn(|| self.status(app)))
                .collect();
            requests
                .into_iter()
                .map(|request| {
                    request.join().map_err(|_| {
                        CheckError::Command(tr!("Request was interrupted", "Abfrage abgebrochen"))
                    })?
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::sources::testing::{FakeFetcher, app};

    fn game(folder: &Path, info: &str) -> InstalledApp {
        let resources = folder.join("Contents/Resources");
        fs::create_dir_all(&resources).unwrap();
        fs::write(resources.join("goggame-1.info"), info).unwrap();
        InstalledApp {
            path: folder.to_owned(),
            ..app("Game.app", "com.gog", "1.0", "1")
        }
    }

    #[test]
    fn build_numbers_decide() {
        let answer = r#"{"items":[{"build_id":"20","version_name":"1.4"},{"build_id":"10"}]}"#;
        let source = GogSource::new(Arc::new(FakeFetcher(vec![("/1/os/osx", answer)])));
        for (info, expected) in [
            (
                "\u{feff}{\"gameId\":\"1\",\"buildId\":\"20\"}",
                UpdateStatus::UpToDate,
            ),
            (
                r#"{"gameId":"1","buildId":"10","languages":["de-DE"]}"#,
                UpdateStatus::Outdated {
                    latest: "1.4".to_owned(),
                    major: false,
                },
            ),
            (
                r#"{"gameId":"1"}"#,
                UpdateStatus::unknown(Reason::GogGameWithoutBuild),
            ),
        ] {
            let folder = TempDir::new().unwrap();
            let app = game(&folder.path().join("Game.app"), info);
            assert!(source.claims(&app));
            let language = if info.contains("de-DE") { "de" } else { "en" };
            assert_eq!(source.package(&app), Some(format!("1/{language}")));
            assert_eq!(source.check(&[&app]).unwrap(), [expected]);
        }
    }

    #[test]
    fn apps_inside_a_game_folder_belong_to_the_game() {
        let folder = TempDir::new().unwrap();
        let parent = game(folder.path(), r#"{"gameId":"1"}"#);
        let inner = InstalledApp {
            path: parent.path.join("Inner.app"),
            ..parent
        };
        let source = GogSource::new(Arc::new(FakeFetcher(Vec::new())));
        assert!(source.claims(&inner));
        assert!(!source.claims(&app("Other.app", "x", "1", "")));
    }
}

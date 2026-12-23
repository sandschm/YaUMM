//! Offline installers from the GOG library of the user.

use super::package;
use crate::check::CheckEntry;
use crate::download::{DownloadRequest, FileName, file_name_of};
use crate::fetch::{DownloadLocator, FetchError};
use crate::gog::{GogClient, GogSession, Installer};
use crate::secrets::SecretStore;
use crate::signature::Publisher;
use crate::tr;

const FOLDER: &str = "gog";
const FALLBACK_LANGUAGE: &str = "en";
/// GOG sp. z o.o. The games themselves are often unsigned.
const GOG_TEAM: &str = "9WS36Q8886";

#[derive(Debug)]
pub struct GogLocator<S> {
    client: GogClient,
    session: GogSession<GogClient, S>,
}

impl<S: SecretStore> GogLocator<S> {
    pub fn new(client: GogClient, session: GogSession<GogClient, S>) -> Self {
        Self { client, session }
    }
}

impl<S: SecretStore> DownloadLocator for GogLocator<S> {
    fn locate(&self, entry: &CheckEntry) -> Result<Vec<DownloadRequest>, FetchError> {
        let (id, language) = split_package(package(entry)?).ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "The GOG number of the game is unknown",
                "Die Spielnummer von GOG ist unbekannt"
            ))
        })?;
        let installer = choose(self.client.mac_installers(id)?, language).ok_or_else(|| {
            FetchError::NotAvailable(tr!(
                "GOG offers no installer for macOS",
                "GOG bietet keinen Installer für macOS an"
            ))
        })?;
        let access_token = self.session.access_token()?;
        installer
            .files
            .iter()
            .map(|file| {
                let download = self.client.resolve(file, &access_token)?;
                let name = file_name_of(&download.url).ok_or_else(|| {
                    FetchError::NotAvailable(tr!(
                        "GOG gives no file name",
                        "GOG nennt keinen Dateinamen"
                    ))
                })?;
                Ok(DownloadRequest {
                    checksum: self.client.checksum(&download)?,
                    url: download.url,
                    file_name: FileName::Complete(name),
                    folder: FOLDER,
                    publisher: Publisher::Team(GOG_TEAM),
                })
            })
            .collect()
    }
}

/// Splits e.g. `1207658696/de`.
fn split_package(package: &str) -> Option<(u64, &str)> {
    let (id, language) = package.split_once('/')?;
    Some((id.parse().ok()?, language))
}

fn choose(installers: Vec<Installer>, language: &str) -> Option<Installer> {
    let position = |wanted: &str| {
        installers
            .iter()
            .position(|installer| installer.language == wanted)
    };
    let index = position(language)
        .or_else(|| position(FALLBACK_LANGUAGE))
        .or_else(|| (!installers.is_empty()).then_some(0))?;
    installers.into_iter().nth(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installers(languages: &[&str]) -> Vec<Installer> {
        languages
            .iter()
            .map(|language| {
                let json = format!(
                    r#"{{"name":"x","os":"mac","language":"{language}","version":null,"files":[]}}"#
                );
                serde_json::from_str(&json).unwrap()
            })
            .collect()
    }

    #[test]
    fn installed_language_is_preferred() {
        let chosen = |available: &[&str], wanted| {
            choose(installers(available), wanted).map(|installer| installer.language)
        };
        assert_eq!(chosen(&["en", "de"], "de").as_deref(), Some("de"));
        assert_eq!(chosen(&["fr", "en"], "de").as_deref(), Some("en"));
        assert_eq!(chosen(&["fr"], "de").as_deref(), Some("fr"));
        assert_eq!(chosen(&[], "de"), None);
    }

    #[test]
    fn package_names_are_split() {
        assert_eq!(split_package("1207658696/de"), Some((1_207_658_696, "de")));
        assert_eq!(split_package("abc/de"), None);
        assert_eq!(split_package("1207658696"), None);
    }
}

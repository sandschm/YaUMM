//! HTTP access to GOG.

use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::Event;
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use url::Url;

use super::GogError;
use super::auth::{
    CLIENT_ID, CLIENT_SECRET, Grant, REDIRECT_URI, RawTokenResponse, TokenEndpoint, TokenResponse,
};
use crate::checksum::{Algorithm, Checksum};
use crate::secrets::Secret;
use crate::tr;

const TOKEN_URL: &str = "https://auth.gog.com/token";
const API_HOST: &str = "api.gog.com";
const TIMEOUT: Duration = Duration::from_secs(30);

/// An offline installer for macOS in one language.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Installer {
    pub name: String,
    os: String,
    pub language: String,
    pub version: Option<String>,
    pub files: Vec<InstallerFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct InstallerFile {
    pub size: u64,
    pub downlink: String,
}

/// A time-limited address of an installer file.
#[derive(Debug, Clone, Deserialize)]
pub struct ResolvedDownload {
    #[serde(rename = "downlink")]
    pub url: String,
    #[serde(rename = "checksum")]
    checksum_url: Option<String>,
}

#[derive(Deserialize)]
struct Product {
    downloads: Downloads,
}

#[derive(Deserialize)]
struct Downloads {
    installers: Vec<Installer>,
}

#[derive(Debug, Clone)]
pub struct GogClient {
    http: Client,
}

impl GogClient {
    pub fn new() -> Result<Self, GogError> {
        // Without a valid login GOG redirects to a web page. Redirects are
        // therefore treated as an answer instead of being followed.
        let http = Client::builder()
            .https_only(true)
            .redirect(Policy::none())
            .timeout(TIMEOUT)
            .build()?;
        Ok(Self { http })
    }

    /// Lists the macOS installers of a game. Works without a login.
    pub fn mac_installers(&self, product_id: u64) -> Result<Vec<Installer>, GogError> {
        let url = format!("https://{API_HOST}/products/{product_id}?expand=downloads");
        let product: Product = read_json(self.http.get(url).send()?)?;
        Ok(only_mac(product.downloads.installers))
    }

    /// Asks for the real download address of an owned installer file.
    pub fn resolve(
        &self,
        file: &InstallerFile,
        access_token: &Secret,
    ) -> Result<ResolvedDownload, GogError> {
        ensure_api_address(&file.downlink)?;
        let request = self
            .http
            .get(&file.downlink)
            .bearer_auth(access_token.expose());
        read_json(request.send()?)
    }

    /// Reads the checksum that GOG publishes for a file, if there is one.
    pub fn checksum(&self, download: &ResolvedDownload) -> Result<Option<Checksum>, GogError> {
        let Some(url) = download
            .checksum_url
            .as_deref()
            .filter(|url| !url.is_empty())
        else {
            return Ok(None);
        };
        let response = self.http.get(url).send()?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let body = ensure_success(response)?.text()?;
        checksum_from_xml(&body).map(Some)
    }
}

impl TokenEndpoint for GogClient {
    fn request_token(&self, grant: Grant<'_>) -> Result<TokenResponse, GogError> {
        let mut parameters = vec![("client_id", CLIENT_ID), ("client_secret", CLIENT_SECRET)];
        match grant {
            Grant::AuthorizationCode(code) => parameters.extend([
                ("grant_type", "authorization_code"),
                ("code", code.expose()),
                ("redirect_uri", REDIRECT_URI),
            ]),
            Grant::RefreshToken(token) => parameters.extend([
                ("grant_type", "refresh_token"),
                ("refresh_token", token.expose()),
            ]),
        }
        let response = self.http.get(TOKEN_URL).query(&parameters).send()?;
        if response.status().is_client_error() {
            return Err(GogError::Rejected(response.status().as_u16()));
        }
        read_json::<RawTokenResponse>(response).map(TokenResponse::from)
    }
}

fn only_mac(installers: Vec<Installer>) -> Vec<Installer> {
    installers
        .into_iter()
        .filter(|installer| installer.os == "mac")
        .collect()
}

/// The access token must only ever be sent to GOG itself.
fn ensure_api_address(address: &str) -> Result<(), GogError> {
    let is_api = Url::parse(address)
        .is_ok_and(|url| url.scheme() == "https" && url.host_str() == Some(API_HOST));
    if is_api {
        Ok(())
    } else {
        Err(GogError::InvalidResponse(tr!(
            "Download address does not belong to GOG",
            "Download-Adresse gehört nicht zu GOG"
        )))
    }
}

fn ensure_success(response: Response) -> Result<Response, GogError> {
    let status = response.status();
    match status {
        _ if status.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
            Err(GogError::Rejected(status.as_u16()))
        }
        _ if status.is_redirection() => Err(GogError::Rejected(status.as_u16())),
        _ => Err(GogError::UnexpectedStatus(status.as_u16())),
    }
}

fn read_json<T: DeserializeOwned>(response: Response) -> Result<T, GogError> {
    Ok(ensure_success(response)?.json()?)
}

/// The document looks like `<file name="…" md5="…" total_size="…">…</file>`.
fn checksum_from_xml(xml: &str) -> Result<Checksum, GogError> {
    let invalid = |reason: String| {
        GogError::InvalidResponse(tr!("Checksum: {reason}", "Prüfsumme: {reason}"))
    };
    let mut reader = Reader::from_str(xml);
    loop {
        match reader
            .read_event()
            .map_err(|error| invalid(error.to_string()))?
        {
            Event::Start(tag) | Event::Empty(tag) if tag.name().as_ref() == "file" => {
                let attribute = tag
                    .try_get_attribute("md5")
                    .map_err(|error| invalid(error.to_string()))?
                    .ok_or_else(|| {
                        invalid(tr!("attribute md5 is missing", "Attribut md5 fehlt"))
                    })?;
                return Checksum::parse(Algorithm::Md5, &attribute.value).ok_or_else(|| {
                    invalid(tr!("not a valid MD5 value", "kein gültiger MD5-Wert"))
                });
            }
            Event::Eof => {
                return Err(invalid(tr!(
                    "element file is missing",
                    "Element file fehlt"
                )));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRODUCT: &str = r#"{"id":1,"title":"Test","downloads":{"installers":[
        {"id":"w","name":"Test","os":"windows","language":"en","version":"1","files":[]},
        {"id":"m","name":"Test","os":"mac","language":"en","version":null,"files":[
            {"id":"en2installer0","size":42,"downlink":"https://api.gog.com/products/1/downlink/installer/en2installer0"}]}
    ]}}"#;

    #[test]
    fn only_mac_installers_are_kept() {
        let product: Product = serde_json::from_str(PRODUCT).unwrap();
        let installers = only_mac(product.downloads.installers);
        assert_eq!(installers.len(), 1);
        assert_eq!(installers[0].files[0].size, 42);
        assert_eq!(installers[0].version, None);
    }

    #[test]
    fn token_is_only_sent_to_the_api_host() {
        assert!(ensure_api_address("https://api.gog.com/products/1/downlink").is_ok());
        for address in [
            "https://evil.example/products/1",
            "https://api.gog.com.evil.example/",
            "http://api.gog.com/products/1",
            "https://api.gog.com@evil.example/",
        ] {
            assert!(ensure_api_address(address).is_err(), "{address}");
        }
    }

    #[test]
    fn md5_is_read_from_the_checksum_document() {
        let xml = r#"<file name="a.pkg" md5="D41D8CD98F00B204E9800998ECF8427E" total_size="0"><chunk id="0"/></file>"#;
        let expected = Checksum::parse(Algorithm::Md5, "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(checksum_from_xml(xml).ok(), expected);
    }

    #[test]
    fn broken_checksum_documents_are_rejected() {
        for xml in ["", "<html></html>", "<file/>", r#"<file md5="xyz"/>"#] {
            assert!(checksum_from_xml(xml).is_err(), "{xml}");
        }
    }
}

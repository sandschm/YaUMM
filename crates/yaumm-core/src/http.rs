//! Plain text requests for public, unauthenticated services.

use std::time::Duration;

use reqwest::blocking::Client;
use reqwest::header::LOCATION;
use reqwest::redirect::Policy;
use thiserror::Error;

use crate::tr;

const TIMEOUT: Duration = Duration::from_secs(30);
const USER_AGENT: &str = concat!("yaumm/", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Error)]
#[error("{}", tr!("Request failed: {}", "Abfrage fehlgeschlagen: {}", .0))]
pub struct HttpError(#[from] reqwest::Error);

impl HttpError {
    /// What the server answered, if it did.
    pub(crate) fn status(&self) -> Option<u16> {
        self.0.status().map(|status| status.as_u16())
    }
}

pub trait TextFetcher: Send + Sync {
    fn fetch(&self, url: &str) -> Result<String, HttpError>;
}

/// Finds out where an address leads without going there.
pub trait RedirectResolver: Send + Sync {
    fn target(&self, url: &str) -> Result<Option<String>, HttpError>;
}

#[derive(Debug, Clone)]
pub struct HttpFetcher(Client);

impl HttpFetcher {
    pub fn new() -> Result<Self, HttpError> {
        Ok(Self(client(TIMEOUT)?))
    }
}

impl TextFetcher for HttpFetcher {
    fn fetch(&self, url: &str) -> Result<String, HttpError> {
        Ok(self.0.get(url).send()?.error_for_status()?.text()?)
    }
}

#[derive(Debug, Clone)]
pub struct HttpRedirectResolver(Client);

impl HttpRedirectResolver {
    pub fn new() -> Result<Self, HttpError> {
        let client = Client::builder()
            .https_only(true)
            .user_agent(USER_AGENT)
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .build()?;
        Ok(Self(client))
    }
}

impl RedirectResolver for HttpRedirectResolver {
    fn target(&self, url: &str) -> Result<Option<String>, HttpError> {
        let response = self.0.get(url).send()?.error_for_status()?;
        let location = response.headers().get(LOCATION);
        Ok(location
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned))
    }
}

pub(crate) fn client(timeout: Duration) -> Result<Client, reqwest::Error> {
    Client::builder()
        .https_only(true)
        .user_agent(USER_AGENT)
        .timeout(timeout)
        .build()
}

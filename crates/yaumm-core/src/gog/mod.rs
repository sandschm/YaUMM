//! Access to GOG through its unofficial web API.

mod auth;
mod client;

use thiserror::Error;

use crate::secrets::SecretError;

pub use auth::{GogSession, Grant, TokenEndpoint, TokenResponse, authorization_code, login_url};
pub use client::{GogClient, Installer, InstallerFile, ResolvedDownload};

#[derive(Debug, Error)]
pub enum GogError {
    #[error("Nicht bei GOG angemeldet")]
    NotLoggedIn,
    #[error("GOG hat die Anmeldung abgelehnt (HTTP {0}). Bitte neu anmelden")]
    Rejected(u16),
    #[error("GOG antwortet mit HTTP {0}")]
    UnexpectedStatus(u16),
    #[error("Verbindung zu GOG fehlgeschlagen: {0}")]
    Http(reqwest::Error),
    #[error("Unerwartete Antwort von GOG: {0}")]
    InvalidResponse(String),
    #[error(transparent)]
    Secret(#[from] SecretError),
}

impl From<reqwest::Error> for GogError {
    /// Token requests carry secrets in the URL, so the URL is dropped here.
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error.without_url())
    }
}

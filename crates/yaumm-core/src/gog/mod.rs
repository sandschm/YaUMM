//! Access to GOG through its unofficial web API.

mod auth;
mod client;

use thiserror::Error;

use crate::secrets::SecretError;
use crate::tr;

pub use auth::{GogSession, Grant, TokenEndpoint, TokenResponse, authorization_code, login_url};
pub use client::{GogClient, Installer, InstallerFile, ResolvedDownload};

#[derive(Debug, Error)]
pub enum GogError {
    #[error("{}", tr!("Not signed in to GOG", "Nicht bei GOG angemeldet"))]
    NotLoggedIn,
    #[error("{}", tr!("GOG rejected the sign-in (HTTP {}). Please sign in again", "GOG hat die Anmeldung abgelehnt (HTTP {}). Bitte neu anmelden", .0))]
    Rejected(u16),
    #[error("{}", tr!("GOG answers with HTTP {}", "GOG antwortet mit HTTP {}", .0))]
    UnexpectedStatus(u16),
    #[error("{}", tr!("Connection to GOG failed: {}", "Verbindung zu GOG fehlgeschlagen: {}", .0))]
    Http(reqwest::Error),
    #[error("{}", tr!("Unexpected answer from GOG: {}", "Unerwartete Antwort von GOG: {}", .0))]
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

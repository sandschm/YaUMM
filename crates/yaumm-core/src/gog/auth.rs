//! Login flow and token handling.

use serde::Deserialize;
use url::Url;

use super::GogError;
use crate::secrets::{Secret, SecretStore};

// Public identifiers of the GOG Galaxy client, documented at
// https://gogapidocs.readthedocs.io/en/latest/auth.html. They identify the
// client software and are not credentials of a user.
pub(super) const CLIENT_ID: &str = "46899977096215655";
pub(super) const CLIENT_SECRET: &str =
    "9d85c43b1482497dbbce61f6e4aa173a433796eeae2ca8c5f6129f2dc4de46d9";
pub(super) const REDIRECT_URI: &str = "https://embed.gog.com/on_login_success?origin=client";

const AUTH_URL: &str = "https://auth.gog.com/auth";
const REDIRECT_HOST: &str = "embed.gog.com";
const REDIRECT_PATH: &str = "/on_login_success";

/// Address of GOG's own login page.
pub fn login_url() -> Result<String, GogError> {
    let parameters = [
        ("client_id", CLIENT_ID),
        ("redirect_uri", REDIRECT_URI),
        ("response_type", "code"),
        ("layout", "client2"),
    ];
    Url::parse_with_params(AUTH_URL, parameters)
        .map(String::from)
        .map_err(|error| GogError::InvalidResponse(error.to_string()))
}

/// Extracts the one-time login code if `address` is GOG's success page.
pub fn authorization_code(address: &str) -> Option<Secret> {
    let url = Url::parse(address).ok()?;
    let is_success_page = url.scheme() == "https"
        && url.host_str() == Some(REDIRECT_HOST)
        && url.path() == REDIRECT_PATH;
    if !is_success_page {
        return None;
    }
    url.query_pairs()
        .find(|(key, value)| key == "code" && !value.is_empty())
        .map(|(_, value)| Secret::new(value))
}

/// What is offered to GOG in return for an access token.
#[derive(Debug, Clone, Copy)]
pub enum Grant<'a> {
    AuthorizationCode(&'a Secret),
    RefreshToken(&'a Secret),
}

#[derive(Debug, Clone)]
pub struct TokenResponse {
    pub access_token: Secret,
    pub refresh_token: Secret,
}

#[derive(Deserialize)]
pub(super) struct RawTokenResponse {
    access_token: String,
    refresh_token: String,
}

impl From<RawTokenResponse> for TokenResponse {
    fn from(raw: RawTokenResponse) -> Self {
        Self {
            access_token: Secret::new(raw.access_token),
            refresh_token: Secret::new(raw.refresh_token),
        }
    }
}

pub trait TokenEndpoint {
    fn request_token(&self, grant: Grant<'_>) -> Result<TokenResponse, GogError>;
}

/// Turns the stored refresh token into short-lived access tokens.
#[derive(Debug)]
pub struct GogSession<E, S> {
    endpoint: E,
    store: S,
}

impl<E: TokenEndpoint, S: SecretStore> GogSession<E, S> {
    pub fn new(endpoint: E, store: S) -> Self {
        Self { endpoint, store }
    }

    /// Completes a login and remembers it.
    pub fn login(&self, code: &Secret) -> Result<Secret, GogError> {
        self.redeem(Grant::AuthorizationCode(code))
    }

    /// Returns a fresh access token for the stored login.
    pub fn access_token(&self) -> Result<Secret, GogError> {
        let refresh_token = self.store.load()?.ok_or(GogError::NotLoggedIn)?;
        self.redeem(Grant::RefreshToken(&refresh_token))
    }

    pub fn logout(&self) -> Result<(), GogError> {
        Ok(self.store.delete()?)
    }

    fn redeem(&self, grant: Grant<'_>) -> Result<Secret, GogError> {
        let tokens = self.endpoint.request_token(grant)?;
        // GOG may rotate the refresh token, so the newest one is always kept.
        self.store.save(&tokens.refresh_token)?;
        Ok(tokens.access_token)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::secrets::SecretError;

    #[derive(Default)]
    struct MemoryStore(RefCell<Option<Secret>>);

    impl SecretStore for MemoryStore {
        fn load(&self) -> Result<Option<Secret>, SecretError> {
            Ok(self.0.borrow().clone())
        }
        fn save(&self, secret: &Secret) -> Result<(), SecretError> {
            *self.0.borrow_mut() = Some(secret.clone());
            Ok(())
        }
        fn delete(&self) -> Result<(), SecretError> {
            *self.0.borrow_mut() = None;
            Ok(())
        }
    }

    /// Answers with tokens derived from the grant, or rejects everything.
    struct FakeEndpoint {
        accepts: bool,
    }

    impl TokenEndpoint for FakeEndpoint {
        fn request_token(&self, grant: Grant<'_>) -> Result<TokenResponse, GogError> {
            if !self.accepts {
                return Err(GogError::Rejected(400));
            }
            let origin = match grant {
                Grant::AuthorizationCode(code) => format!("code-{}", code.expose()),
                Grant::RefreshToken(token) => format!("refresh-{}", token.expose()),
            };
            Ok(TokenResponse {
                access_token: Secret::new(format!("access-{origin}")),
                refresh_token: Secret::new(format!("next-{origin}")),
            })
        }
    }

    fn session(accepts: bool, stored: Option<&str>) -> GogSession<FakeEndpoint, MemoryStore> {
        let store = MemoryStore(RefCell::new(stored.map(Secret::new)));
        GogSession::new(FakeEndpoint { accepts }, store)
    }

    #[test]
    fn code_is_read_from_the_success_page() {
        let code =
            authorization_code("https://embed.gog.com/on_login_success?origin=client&code=a%2Bb");
        assert_eq!(code, Some(Secret::new("a+b")));
    }

    #[test]
    fn code_is_ignored_on_other_pages() {
        for address in [
            "https://evil.example/on_login_success?code=abc",
            "https://embed.gog.com.evil.example/on_login_success?code=abc",
            "http://embed.gog.com/on_login_success?code=abc",
            "https://embed.gog.com/other?code=abc",
            "https://embed.gog.com/on_login_success?origin=client",
            "https://embed.gog.com/on_login_success?code=",
            "not a url",
        ] {
            assert_eq!(authorization_code(address), None, "{address}");
        }
    }

    #[test]
    fn login_url_points_to_gog_and_omits_the_client_secret() {
        let url = login_url().unwrap();
        assert!(url.starts_with("https://auth.gog.com/auth?client_id="));
        assert!(!url.contains(CLIENT_SECRET));
    }

    #[test]
    fn login_stores_the_refresh_token() {
        let session = session(true, None);
        let access = session.login(&Secret::new("x")).unwrap();
        assert_eq!(access, Secret::new("access-code-x"));
        assert_eq!(
            session.store.load().unwrap(),
            Some(Secret::new("next-code-x"))
        );
    }

    #[test]
    fn renewal_replaces_the_stored_token() {
        let session = session(true, Some("old"));
        let access = session.access_token().unwrap();
        assert_eq!(access, Secret::new("access-refresh-old"));
        assert_eq!(
            session.store.load().unwrap(),
            Some(Secret::new("next-refresh-old"))
        );
    }

    #[test]
    fn missing_login_is_reported() {
        let result = session(true, None).access_token();
        assert!(matches!(result, Err(GogError::NotLoggedIn)));
    }

    #[test]
    fn rejected_renewal_keeps_the_stored_token() {
        let session = session(false, Some("old"));
        assert!(matches!(
            session.access_token(),
            Err(GogError::Rejected(400))
        ));
        assert_eq!(session.store.load().unwrap(), Some(Secret::new("old")));
    }

    #[test]
    fn logout_removes_the_token() {
        let session = session(true, Some("old"));
        session.logout().unwrap();
        assert_eq!(session.store.load().unwrap(), None);
    }
}

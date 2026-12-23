//! Storage of credentials outside of configuration files.

use std::fmt;

use security_framework::passwords;
use thiserror::Error;

use crate::tr;

/// `errSecItemNotFound` from Apple's Security framework.
const ITEM_NOT_FOUND: i32 = -25300;

/// A sensitive value that never shows up in debug output.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Hands out the plain value. Never log the result.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret(***)")
    }
}

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("{}", tr!("Access to the keychain failed: {}", "Zugriff auf den Schlüsselbund fehlgeschlagen: {}", .0))]
    Keychain(#[from] security_framework::base::Error),
    #[error("{}", tr!("The keychain entry is not valid text", "Der Eintrag im Schlüsselbund ist kein gültiger Text"))]
    InvalidEncoding,
}

/// Keeps exactly one secret.
pub trait SecretStore {
    fn load(&self) -> Result<Option<Secret>, SecretError>;
    fn save(&self, secret: &Secret) -> Result<(), SecretError>;
    fn delete(&self) -> Result<(), SecretError>;
}

/// Stores the secret in the login keychain of the current user.
#[derive(Debug)]
pub struct KeychainStore {
    service: String,
    account: String,
}

impl KeychainStore {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
        }
    }
}

impl SecretStore for KeychainStore {
    fn load(&self) -> Result<Option<Secret>, SecretError> {
        match passwords::get_generic_password(&self.service, &self.account) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|value| Some(Secret::new(value)))
                .map_err(|_| SecretError::InvalidEncoding),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self, secret: &Secret) -> Result<(), SecretError> {
        passwords::set_generic_password(&self.service, &self.account, secret.expose().as_bytes())?;
        Ok(())
    }

    fn delete(&self) -> Result<(), SecretError> {
        match passwords::delete_generic_password(&self.service, &self.account) {
            Err(error) if error.code() != ITEM_NOT_FOUND => Err(error.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_the_value() {
        assert_eq!(format!("{:?}", Secret::new("geheim")), "Secret(***)");
    }
}

//! Reviewed exceptions for matching apps with the catalog.

use std::collections::HashMap;

use serde::Deserialize;

use crate::check::Reason;

const BUILT_IN: &str = include_str!("mapping.toml");

/// How a particular app relates to its catalog entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Catalogue entry, if the file name of the app does not lead to it.
    pub cask: Option<String>,
    /// Maintained by Microsoft AutoUpdate.
    #[serde(default)]
    pub microsoft: bool,
    /// Leading components that only the installed app has.
    #[serde(default)]
    pub skip_installed_components: usize,
    /// Number of components that both sides have in common.
    pub compare_components: Option<usize>,
    /// Why versions of this app cannot be compared.
    pub incomparable: Option<Reason>,
}

/// Rules by bundle ID.
#[derive(Debug, Default, Deserialize)]
#[serde(transparent)]
pub struct Mapping(HashMap<String, Rule>);

impl Mapping {
    pub fn built_in() -> Result<Self, toml::de::Error> {
        Self::parse(BUILT_IN)
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub fn rule(&self, bundle_id: &str) -> Option<&Rule> {
        self.0.get(bundle_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_rules_are_valid() {
        let mapping = Mapping::built_in().unwrap();
        assert!(mapping.rule("com.microsoft.Word").unwrap().microsoft);
        assert!(mapping.rule("unknown").is_none());
    }

    #[test]
    fn typing_errors_are_rejected() {
        assert!(Mapping::parse("[\"a.b\"]\ncaskk = \"x\"").is_err());
    }
}

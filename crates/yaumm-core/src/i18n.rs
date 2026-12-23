//! The languages of the user interface.
//!
//! Every text is written in both languages where it is used, with [`tr!`](crate::tr).
//! So the compiler makes sure that none is missing and that both use the same
//! placeholders.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "de")]
    German,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::German];

    /// Chooses the best language for a tag such as `de-AT`.
    pub fn from_tag(tag: &str) -> Self {
        match tag.split(['-', '_']).next() {
            Some("de") => Self::German,
            _ => Self::English,
        }
    }

    /// The name of the language in the language itself.
    pub const fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
        }
    }
}

static IS_GERMAN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static OVERRIDE: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn current() -> Language {
    let global = if IS_GERMAN.load(Ordering::Relaxed) {
        Language::German
    } else {
        Language::English
    };
    OVERRIDE.get().unwrap_or(global)
}

/// Applies to all texts that are created from now on.
pub fn set_current(language: Language) {
    IS_GERMAN.store(language == Language::German, Ordering::Relaxed);
}

/// Uses another language on this thread only, e.g. in a test.
pub fn override_on_this_thread(language: Option<Language>) {
    OVERRIDE.set(language);
}

/// Formats a text in the current language: English first, then German.
#[macro_export]
macro_rules! tr {
    ($english:literal, $german:literal $(, $argument:expr)* $(,)?) => {
        match $crate::i18n::current() {
            $crate::i18n::Language::English => format!($english $(, $argument)*),
            $crate::i18n::Language::German => format!($german $(, $argument)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_is_only_used_for_german_systems() {
        for tag in ["de", "de-DE", "de_AT", "de-CH"] {
            assert_eq!(Language::from_tag(tag), Language::German, "{tag}");
        }
        for tag in ["en-US", "fr-FR", "den", ""] {
            assert_eq!(Language::from_tag(tag), Language::English, "{tag}");
        }
    }

    #[test]
    fn texts_follow_the_language() {
        let text = |count: u32| tr!("{count} of {}", "{count} von {}", 9);
        assert_eq!(text(1), "1 of 9");
        override_on_this_thread(Some(Language::German));
        assert_eq!(text(2), "2 von 9");
        override_on_this_thread(None);
        assert_eq!(text(3), "3 of 9");
    }
}

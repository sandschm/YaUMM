//! Settings of the user.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::i18n::Language;
use crate::tr;

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("{}", tr!("Settings not accessible: {}", "Einstellungen nicht zugänglich: {}", .0))]
    Io(#[from] io::Error),
    #[error("{}", tr!("Settings not readable: {}", "Einstellungen nicht lesbar: {}", .0))]
    Read(#[from] toml::de::Error),
    #[error("{}", tr!("Settings could not be saved: {}", "Einstellungen nicht speicherbar: {}", .0))]
    Write(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Folder for downloads, if the user chose one.
    pub download_directory: Option<PathBuf>,
    /// The language of the system, if the user chose none.
    pub language: Option<Language>,
    pub theme: Theme,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Settings {
    /// A missing file means that nothing has been changed yet.
    pub fn load(file: &Path) -> Result<Self, SettingsError> {
        match fs::read_to_string(file) {
            Ok(text) => Ok(toml::from_str(&text)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, file: &Path) -> Result<(), SettingsError> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        Ok(fs::write(file, toml::to_string_pretty(self)?)?)
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("YaUMM/settings.toml");
        assert_eq!(Settings::load(&file).unwrap(), Settings::default());
        let settings = Settings {
            download_directory: Some(PathBuf::from("/Volumes/Externe Platte/Updates")),
            language: Some(Language::German),
            theme: Theme::Dark,
        };
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file).unwrap(), settings);
    }

    #[test]
    fn settings_of_older_versions_are_still_valid() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("settings.toml");
        fs::write(&file, "download_directory = \"/x\"").unwrap();
        let settings = Settings::load(&file).unwrap();
        assert_eq!(settings.language, None);
        assert_eq!(settings.theme, Theme::System);
    }

    #[test]
    fn broken_settings_are_not_overwritten_silently() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("settings.toml");
        fs::write(&file, "download_directory = 5").unwrap();
        assert!(Settings::load(&file).is_err());
    }
}

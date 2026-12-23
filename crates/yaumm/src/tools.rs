//! Package managers that may or may not be installed.

use std::env;
use std::path::{Path, PathBuf};

use yaumm_core::tr;

const HOMEBREW_PREFIXES: [&str; 2] = ["/opt/homebrew", "/usr/local"];

/// None of these tools is required. What is missing is simply left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    /// The folder that contains `bin/brew`.
    pub homebrew: Option<PathBuf>,
    pub sdkman: Option<PathBuf>,
}

impl Tools {
    pub fn detect(home: &Path) -> Self {
        let sdkman = env::var_os("SDKMAN_DIR").map_or_else(|| home.join(".sdkman"), PathBuf::from);
        Self::among(&HOMEBREW_PREFIXES.map(PathBuf::from), sdkman)
    }

    fn among(homebrew_prefixes: &[PathBuf], sdkman: PathBuf) -> Self {
        let homebrew = homebrew_prefixes
            .iter()
            .find(|prefix| prefix.join("bin/brew").exists())
            .cloned();
        let has_sdkman = sdkman.join("bin/sdkman-init.sh").exists();
        Self {
            homebrew,
            sdkman: has_sdkman.then_some(sdkman),
        }
    }

    /// The names of the installed ones for use in a sentence.
    pub fn names(&self) -> Option<String> {
        match (&self.homebrew, &self.sdkman) {
            (Some(_), Some(_)) => Some(tr!("Homebrew and SDKMAN", "Homebrew und SDKMAN")),
            (Some(_), None) => Some("Homebrew".to_owned()),
            (None, Some(_)) => Some("SDKMAN".to_owned()),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn missing_tools_are_not_an_error() {
        let folder = TempDir::new().unwrap();
        let brew = folder.path().join("brew");
        let sdkman = folder.path().join("sdkman");
        let detect = || Tools::among(std::slice::from_ref(&brew), sdkman.clone());
        assert_eq!(detect(), Tools::default());
        assert_eq!(detect().names(), None);

        fs::create_dir_all(brew.join("bin")).unwrap();
        fs::write(brew.join("bin/brew"), "").unwrap();
        assert_eq!(detect().names().as_deref(), Some("Homebrew"));
        fs::create_dir_all(sdkman.join("bin")).unwrap();
        fs::write(sdkman.join("bin/sdkman-init.sh"), "").unwrap();
        assert_eq!(detect().names().as_deref(), Some("Homebrew and SDKMAN"));
    }
}

//! IDEs that are managed by JetBrains Toolbox.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use super::CaskResolver;
use crate::check::{AppSource, CheckError, SourceKind, UpdateStatus};
use crate::inventory::InstalledApp;

#[derive(Debug)]
pub struct ToolboxSource {
    resolver: Arc<CaskResolver>,
    /// Version by install location, as Toolbox displays it.
    versions: HashMap<PathBuf, String>,
}

#[derive(Default, Deserialize)]
struct State {
    #[serde(default)]
    tools: Vec<Tool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    display_version: String,
    install_location: PathBuf,
}

impl ToolboxSource {
    /// Without a readable state file no app counts as managed by Toolbox.
    pub fn new(resolver: Arc<CaskResolver>, state_file: &Path) -> Self {
        let state: State = fs::read_to_string(state_file)
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        let versions = state
            .tools
            .into_iter()
            .map(|tool| (tool.install_location, tool.display_version))
            .collect();
        Self { resolver, versions }
    }
}

impl AppSource for ToolboxSource {
    fn kind(&self) -> SourceKind {
        SourceKind::JetBrainsToolbox
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        self.versions.contains_key(&app.path)
    }

    fn package(&self, app: &InstalledApp) -> Option<String> {
        self.resolver.cask(app).map(|cask| cask.token.clone())
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        let status = |app: &&InstalledApp| {
            // Android Studio itself only reports "2026.1" for 2026.1.4.
            let app = InstalledApp {
                version: self.versions.get(&app.path).cloned(),
                ..(*app).clone()
            };
            self.resolver.status(&app)
        };
        Ok(apps.iter().map(status).collect())
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::catalog::Catalog;
    use crate::mapping::Mapping;
    use crate::sources::testing::app;

    #[test]
    fn version_from_toolbox_is_used() {
        let folder = TempDir::new().unwrap();
        let state_file = folder.path().join("state.json");
        let state = r#"{"version":1,"tools":[{"toolId":"AndroidStudio",
            "displayVersion":"Rabbit 3 2026.2.3","installLocation":"/Applications/Android Studio.app"}]}"#;
        fs::write(&state_file, state).unwrap();
        let catalog = r#"[{"token":"android-studio","version":"2026.2.3.7,rabbit3-patch1",
            "artifacts":[{"app":["Android Studio.app"]}]}]"#;
        let resolver = Arc::new(CaskResolver::new(
            Catalog::parse(catalog, "arm64_tahoe").unwrap(),
            Mapping::built_in().unwrap(),
        ));
        let source = ToolboxSource::new(resolver, &state_file);
        let studio = app(
            "Android Studio.app",
            "com.google.android.studio",
            "2026.2",
            "AI-262.1",
        );
        assert!(source.claims(&studio));
        assert_eq!(source.check(&[&studio]).unwrap(), [UpdateStatus::UpToDate]);
        assert!(!source.claims(&app("Other.app", "x", "1", "")));
    }
}

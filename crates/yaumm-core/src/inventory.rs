//! Finds installed applications.

use std::fs;
use std::path::{Path, PathBuf};

/// Browsers store web shortcuts as apps with these bundle ID prefixes.
const WEB_APP_PREFIXES: [&str; 5] = [
    "com.brave.Browser.app.",
    "com.google.Chrome.app.",
    "com.microsoft.edgemac.app.",
    "com.vivaldi.Vivaldi.app.",
    "com.apple.Safari.WebApp.",
];
const MAX_DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    pub path: PathBuf,
    pub name: String,
    pub bundle_id: String,
    pub version: Option<String>,
    pub build: Option<String>,
}

impl InstalledApp {
    /// The version to show; a few apps only maintain a build number.
    pub fn display_version(&self) -> Option<&str> {
        self.version.as_deref().or(self.build.as_deref())
    }

    /// File name including the extension, e.g. `VLC.app`.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

pub trait InventoryScanner {
    fn scan(&self) -> Vec<InstalledApp>;
}

/// Reads app bundles from a list of folders.
#[derive(Debug)]
pub struct AppFolderScanner {
    folders: Vec<PathBuf>,
}

impl AppFolderScanner {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self { folders }
    }
}

impl InventoryScanner for AppFolderScanner {
    fn scan(&self) -> Vec<InstalledApp> {
        let mut bundles = Vec::new();
        for folder in &self.folders {
            collect_bundles(folder, MAX_DEPTH, &mut bundles);
        }
        let mut apps: Vec<InstalledApp> = bundles
            .iter()
            .map(|path| read_app(path))
            .filter(|app| !is_web_app(app))
            .collect();
        apps.sort_by_cached_key(|app| (app.name.to_lowercase(), app.path.clone()));
        apps
    }
}

/// Unreadable folders are skipped: the user has no access to them anyway.
fn collect_bundles(folder: &Path, depth: usize, bundles: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "app") {
            bundles.push(path);
        } else if depth > 1 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            collect_bundles(&path, depth - 1, bundles);
        }
    }
}

/// Bundles without a readable description stay in the list, so that nothing
/// disappears silently.
pub(crate) fn read_app(path: &Path) -> InstalledApp {
    // Read as a plain dictionary, because some publishers repeat keys.
    let info = plist::Value::from_file(path.join("Contents/Info.plist"))
        .ok()
        .and_then(plist::Value::into_dictionary)
        .unwrap_or_default();
    let text = |key: &str| {
        info.get(key)
            .and_then(plist::Value::as_string)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    };
    InstalledApp {
        path: path.to_owned(),
        name: path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        bundle_id: text("CFBundleIdentifier").unwrap_or_default(),
        version: text("CFBundleShortVersionString"),
        build: text("CFBundleVersion"),
    }
}

/// Reads the bundle ID of an app, if there is one.
pub fn bundle_id(path: &Path) -> Option<String> {
    Some(read_app(path).bundle_id).filter(|id| !id.is_empty())
}

/// Reads the current version of an app from disk.
pub fn installed_version(path: &Path) -> Option<String> {
    read_app(path).display_version().map(str::to_owned)
}

/// Where an app with Sparkle looks for its own updates.
pub(crate) fn update_feed(path: &Path) -> Option<String> {
    let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?;
    let address = info.as_dictionary()?.get("SUFeedURL")?;
    address.as_string().map(str::to_owned)
}

/// The oldest macOS version that an app supports.
pub(crate) fn minimum_system(path: &Path) -> Option<String> {
    let info = plist::Value::from_file(path.join("Contents/Info.plist")).ok()?;
    let version = info.as_dictionary()?.get("LSMinimumSystemVersion")?;
    version.as_string().map(str::to_owned)
}

fn is_web_app(app: &InstalledApp) -> bool {
    WEB_APP_PREFIXES
        .iter()
        .any(|prefix| app.bundle_id.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn create_app(folder: &Path, name: &str, bundle_id: &str) {
        let contents = folder.join(name).join("Contents");
        fs::create_dir_all(&contents).unwrap();
        let info = format!(
            r#"<?xml version="1.0"?><plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>{bundle_id}</string>
            <key>CFBundleShortVersionString</key><string>1.2</string>
            <key>CFBundleShortVersionString</key><string>1.2</string>
            <key>CFBundleVersion</key><string></string></dict></plist>"#
        );
        fs::write(contents.join("Info.plist"), info).unwrap();
    }

    #[test]
    fn apps_are_found_in_subfolders_but_not_inside_other_apps() {
        let folder = TempDir::new().unwrap();
        create_app(folder.path(), "Beta.app", "x.beta");
        create_app(&folder.path().join("Beta.app"), "Helper.app", "x.helper");
        create_app(&folder.path().join("Group"), "alpha.app", "x.alpha");
        let apps = AppFolderScanner::new(vec![folder.path().to_owned()]).scan();
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["alpha", "Beta"]);
        assert_eq!(apps[0].version.as_deref(), Some("1.2"));
        assert_eq!(apps[0].build, None);
    }

    #[test]
    fn web_shortcuts_are_hidden_and_broken_apps_are_kept() {
        let folder = TempDir::new().unwrap();
        create_app(folder.path(), "YouTube.app", "com.google.Chrome.app.abc");
        create_app(folder.path(), "Google Chrome.app", "com.google.Chrome");
        fs::create_dir_all(folder.path().join("Broken.app")).unwrap();
        let apps = AppFolderScanner::new(vec![
            folder.path().to_owned(),
            folder.path().join("missing"),
        ])
        .scan();
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        assert_eq!(names, ["Broken", "Google Chrome"]);
    }
}

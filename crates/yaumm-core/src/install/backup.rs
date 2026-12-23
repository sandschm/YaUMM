//! Keeps replaced versions, so that they can be restored.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::download::safe_name;
use crate::inventory;

const DESCRIPTION: &str = "backup.toml";
/// Without the extension `.app` macOS does not offer the old version as a
/// second installation of the same app.
const CONTENT: &str = "content";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Description {
    name: String,
    version: Option<String>,
    original_path: PathBuf,
    /// Seconds since 1970.
    created: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    folder: PathBuf,
    description: Description,
}

impl Backup {
    pub fn name(&self) -> &str {
        &self.description.name
    }

    pub fn version(&self) -> Option<&str> {
        self.description.version.as_deref()
    }

    pub fn original_path(&self) -> &Path {
        &self.description.original_path
    }

    /// The app itself.
    pub fn content(&self) -> PathBuf {
        self.folder.join(CONTENT)
    }
}

#[derive(Debug, Clone)]
pub struct BackupStore {
    folder: PathBuf,
}

impl BackupStore {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Moves an app that used to be at `original_path` into the store.
    pub fn take(&self, app: &Path, original_path: &Path) -> io::Result<Backup> {
        let info = inventory::read_app(app);
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let description = Description {
            name: original_path
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            version: info.display_version().map(str::to_owned),
            original_path: original_path.to_owned(),
            created,
        };
        let version = description.version.as_deref().unwrap_or("unbekannt");
        let base = safe_name(&format!("{}-{version}-{created}", description.name));
        let folder = self.new_folder(&base)?;
        // Written first: content without a description would be hard to use.
        let text = toml::to_string_pretty(&description).map_err(io::Error::other)?;
        fs::write(folder.join(DESCRIPTION), text)?;
        fs::rename(app, folder.join(CONTENT))?;
        Ok(Backup {
            folder,
            description,
        })
    }

    /// Lists all backups, newest first.
    pub fn list(&self) -> Vec<Backup> {
        let mut backups: Vec<Backup> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| read_backup(entry.path()))
            .collect();
        backups.sort_by(|a, b| {
            (b.description.created, &b.folder).cmp(&(a.description.created, &a.folder))
        });
        backups
    }

    fn new_folder(&self, base: &str) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.folder)?;
        let mut counter = 1;
        loop {
            let folder = self.folder.join(format!("{base}-{counter}"));
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(folder),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => counter += 1,
                Err(error) => return Err(error),
            }
        }
    }
}

fn read_backup(folder: PathBuf) -> Option<Backup> {
    let text = fs::read_to_string(folder.join(DESCRIPTION)).ok()?;
    let description = toml::from_str(&text).ok()?;
    let backup = Backup {
        folder,
        description,
    };
    backup.content().exists().then_some(backup)
}

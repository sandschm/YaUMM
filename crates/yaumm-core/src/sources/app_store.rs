//! Apps from the Mac App Store.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;

use crate::check::{AppSource, CheckError, Reason, SourceKind, UpdateStatus};
use crate::http::TextFetcher;
use crate::inventory::InstalledApp;

const LOOKUP_URL: &str = "https://itunes.apple.com/lookup";

pub struct AppStoreSource {
    fetcher: Arc<dyn TextFetcher>,
    country: String,
}

impl AppStoreSource {
    /// `country` is the two-letter code of the user's store.
    pub fn new(fetcher: Arc<dyn TextFetcher>, country: impl Into<String>) -> Self {
        Self {
            fetcher,
            country: country.into(),
        }
    }
}

pub(crate) fn app_store_address(bundle_ids: &[&str], country: &str) -> String {
    let ids = bundle_ids.join(",");
    format!("{LOOKUP_URL}?bundleId={ids}&country={country}&entity=macSoftware")
}

#[derive(Deserialize)]
struct Lookup {
    results: Vec<StoreApp>,
}

#[derive(Deserialize)]
struct StoreApp {
    #[serde(rename = "bundleId")]
    bundle_id: String,
    version: String,
}

impl AppSource for AppStoreSource {
    fn kind(&self) -> SourceKind {
        SourceKind::AppStore
    }

    fn claims(&self, app: &InstalledApp) -> bool {
        app.path.join("Contents/_MASReceipt/receipt").exists()
    }

    fn check(&self, apps: &[&InstalledApp]) -> Result<Vec<UpdateStatus>, CheckError> {
        let ids: Vec<&str> = apps.iter().map(|app| app.bundle_id.as_str()).collect();
        let url = app_store_address(&ids, &self.country);
        let lookup: Lookup = serde_json::from_str(&self.fetcher.fetch(&url)?)?;
        let versions: HashMap<String, String> = lookup
            .results
            .into_iter()
            .map(|app| (app.bundle_id, app.version))
            .collect();
        let status = |app: &&InstalledApp| match versions.get(&app.bundle_id) {
            Some(latest) => {
                UpdateStatus::compare(app.version.as_deref(), app.build.as_deref(), latest)
            }
            None => UpdateStatus::unknown(Reason::NotInAppStore),
        };
        Ok(apps.iter().map(status).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::testing::{FakeFetcher, app};

    #[test]
    fn store_versions_are_matched_by_bundle_id() {
        let answer = r#"{"resultCount":2,"results":[
            {"bundleId":"x.b","version":"2.0"},{"bundleId":"x.a","version":"1.0"}]}"#;
        let fetcher = FakeFetcher(vec![("bundleId=x.a,x.b,x.c&country=de", answer)]);
        let source = AppStoreSource::new(Arc::new(fetcher), "de");
        let apps = [
            app("A.app", "x.a", "1.0", "7"),
            app("B.app", "x.b", "1.9", "8"),
            app("C.app", "x.c", "1.0", "9"),
        ];
        let statuses = source.check(&apps.iter().collect::<Vec<_>>()).unwrap();
        assert_eq!(statuses[0], UpdateStatus::UpToDate);
        assert!(matches!(&statuses[1], UpdateStatus::Outdated { latest, .. } if latest == "2.0"));
        assert!(matches!(statuses[2], UpdateStatus::Unknown { .. }));
    }
}

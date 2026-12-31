//! The individual update sources.

mod app_store;
mod cask;
mod custom;
mod formula;
mod gog;
mod sdkman;
mod system;
mod toolbox;

pub use app_store::AppStoreSource;
pub(crate) use app_store::app_store_address;
pub use cask::{
    CaskResolver, CaskroomApps, CaskroomPackages, CatalogSource, Description, MicrosoftSource,
};
pub use custom::ReleaseSource;
pub use formula::FormulaSource;
pub use gog::GogSource;
pub use sdkman::SdkmanSource;
pub use system::SystemSource;
pub use toolbox::ToolboxSource;

#[cfg(test)]
pub(crate) mod testing {
    use std::path::PathBuf;

    use crate::http::{HttpError, TextFetcher};
    use crate::inventory::InstalledApp;

    /// Answers every request that contains the given text.
    pub struct FakeFetcher(pub Vec<(&'static str, &'static str)>);

    impl TextFetcher for FakeFetcher {
        fn fetch(&self, url: &str) -> Result<String, HttpError> {
            let answer = self.0.iter().find(|(part, _)| url.contains(part));
            Ok(answer
                .map(|(_, body)| (*body).to_owned())
                .unwrap_or_default())
        }
    }

    pub fn app(file_name: &str, bundle_id: &str, version: &str, build: &str) -> InstalledApp {
        InstalledApp {
            path: PathBuf::from("/Applications").join(file_name),
            name: file_name.trim_end_matches(".app").to_owned(),
            bundle_id: bundle_id.to_owned(),
            version: (!version.is_empty()).then(|| version.to_owned()),
            build: (!build.is_empty()).then(|| build.to_owned()),
        }
    }
}

//! Where the files of each update source can be downloaded.

mod cask;
mod gog;
mod sdkman;

pub use cask::CaskLocator;
pub use gog::GogLocator;
pub use sdkman::SdkmanLocator;

use crate::check::CheckEntry;
use crate::fetch::FetchError;

fn package(entry: &CheckEntry) -> Result<&str, FetchError> {
    entry.package.as_deref().ok_or_else(|| {
        FetchError::NotAvailable(format!("Für {} ist kein Download bekannt", entry.name))
    })
}

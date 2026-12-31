//! Where the files of each update source can be downloaded.

mod cask;
mod gog;
mod release;
mod sdkman;

pub use cask::CaskLocator;
pub use gog::GogLocator;
pub use release::ReleaseLocator;
pub use sdkman::SdkmanLocator;

use crate::check::CheckEntry;
use crate::fetch::FetchError;
use crate::tr;

fn package(entry: &CheckEntry) -> Result<&str, FetchError> {
    entry.package.as_deref().ok_or_else(|| {
        FetchError::NotAvailable(tr!(
            "No download is known for {}",
            "Für {} ist kein Download bekannt",
            entry.name
        ))
    })
}

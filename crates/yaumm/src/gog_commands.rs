//! Commands around the GOG account.

use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Context, bail};
use yaumm_core::check::{CheckEntry, Reason, SourceKind, UpdateStatus};
use yaumm_core::gog::GogClient;
use yaumm_core::secrets::Secret;
use yaumm_core::tr;

use crate::{download_command, login_window, wiring};

const MEBIBYTE: u64 = 1024 * 1024;

pub fn login() -> anyhow::Result<()> {
    log_in()?;
    println!(
        "{}",
        tr!(
            "Signed in to GOG. The token is in the keychain.",
            "Bei GOG angemeldet. Das Token liegt im Schlüsselbund."
        )
    );
    Ok(())
}

/// Opens the login window and stores the result.
pub fn log_in() -> anyhow::Result<()> {
    let code = request_login_code()?;
    wiring::gog_session()?.login(&code)?;
    Ok(())
}

pub fn status() -> anyhow::Result<()> {
    wiring::gog_session()?.access_token()?;
    println!(
        "{}",
        tr!(
            "The GOG sign-in is valid.",
            "Die Anmeldung bei GOG ist gültig."
        )
    );
    Ok(())
}

pub fn logout() -> anyhow::Result<()> {
    wiring::gog_session()?.logout()?;
    println!(
        "{}",
        tr!(
            "The sign-in was removed from this Mac.",
            "Die Anmeldung wurde von diesem Mac entfernt."
        )
    );
    Ok(())
}

pub fn installers(product_id: u64) -> anyhow::Result<()> {
    for installer in GogClient::new()?.mac_installers(product_id)? {
        let size: u64 = installer.files.iter().map(|file| file.size).sum();
        println!(
            "{} | {} | {} | {} MB",
            installer.name,
            installer.language,
            installer.version.as_deref().unwrap_or("-"),
            size / MEBIBYTE
        );
    }
    Ok(())
}

/// Loads any game of the library, whether it is installed or not.
pub fn download(product_id: u64, language: &str, directory: Option<PathBuf>) -> anyhow::Result<()> {
    let directory = directory.map_or_else(wiring::download_directory, Ok)?;
    let entry = CheckEntry {
        name: tr!("GOG game {product_id}", "GOG-Spiel {product_id}"),
        source: SourceKind::Gog,
        package: Some(format!("{product_id}/{language}")),
        path: None,
        installed: None,
        status: UpdateStatus::unknown(Reason::RequestedDirectly),
    };
    download_command::download(&wiring::gog_fetcher(directory)?, &[&entry])
}

/// The window runs in its own process because macOS allows only one event
/// loop per process, and the later GUI needs that one for itself.
fn request_login_code() -> anyhow::Result<Secret> {
    let output = Command::new(env::current_exe()?)
        .arg(login_window::SUBCOMMAND)
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| {
            tr!(
                "The sign-in window could not be opened",
                "Das Anmeldefenster ließ sich nicht öffnen"
            )
        })?;
    let code = String::from_utf8(output.stdout)?;
    let code = code.trim();
    if !output.status.success() || code.is_empty() {
        bail!(tr!(
            "The sign-in was cancelled",
            "Die Anmeldung wurde abgebrochen"
        ));
    }
    Ok(Secret::new(code))
}

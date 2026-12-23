//! Command line entry point of YaUMM.

mod check_command;
mod download_command;
mod gog_commands;
mod gui;
mod install_command;
mod login_window;
mod processing;
mod selection;
mod tools;
mod wiring;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use selection::Selection;

#[derive(Parser)]
#[command(name = "yaumm", version, about = "Hält Programme auf dem Mac aktuell")]
struct Cli {
    /// Ohne Befehl öffnet sich das Fenster
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Zeigt, wofür es Updates gibt, ohne etwas zu verändern
    Check {
        /// Auch aktuelle Programme anzeigen
        #[arg(long)]
        all: bool,
        /// Vollständiges Ergebnis als JSON ausgeben
        #[arg(long)]
        json: bool,
    },
    /// Lädt Updates in den Download-Ordner und prüft sie, ohne zu installieren
    Download {
        /// Namen der Programme, z. B. VLC oder "java 21"
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        names: Vec<String>,
        /// Alle verfügbaren Updates außer neuen Hauptversionen
        #[arg(long)]
        all: bool,
        /// Zusammen mit --all auch neue Hauptversionen laden
        #[arg(long, requires = "all")]
        major: bool,
        /// Einmalig ein anderer Zielordner
        #[arg(long)]
        directory: Option<PathBuf>,
    },
    /// Lädt, prüft und installiert Updates nach deiner Bestätigung
    Install {
        /// Namen oder Pfade der Programme
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        names: Vec<String>,
        /// Alle verfügbaren Updates außer neuen Hauptversionen
        #[arg(long)]
        all: bool,
        /// Zusammen mit --all auch neue Hauptversionen installieren
        #[arg(long, requires = "all")]
        major: bool,
        /// Ohne Rückfrage installieren; laufende Programme werden übersprungen
        #[arg(long)]
        yes: bool,
    },
    /// Zeigt die aufgehobenen alten Versionen
    Backups,
    /// Holt die zuletzt ersetzte Version eines Programms zurück
    Restore {
        name: String,
        /// Ohne Rückfrage zurückholen
        #[arg(long)]
        yes: bool,
    },
    /// Zeigt oder ändert den Download-Ordner
    Folder { directory: Option<PathBuf> },
    /// GOG-Konto und Offline-Installer
    #[command(subcommand)]
    Gog(GogCommand),
    /// Öffnet das Anmeldefenster und gibt den Login-Code aus (intern)
    #[command(name = login_window::SUBCOMMAND, hide = true)]
    GogLoginWindow,
}

#[derive(Subcommand)]
enum GogCommand {
    /// Meldet dich auf der Webseite von GOG an
    Login,
    /// Prüft, ob die gespeicherte Anmeldung noch gilt
    Status,
    /// Entfernt die gespeicherte Anmeldung von diesem Mac
    Logout,
    /// Zeigt die Mac-Installer eines Spiels
    Installers { product_id: u64 },
    /// Lädt den Mac-Installer eines Spiels
    Download {
        product_id: u64,
        /// Sprache des Installers
        #[arg(long, default_value = "en")]
        language: String,
        /// Einmalig ein anderer Zielordner
        #[arg(long)]
        directory: Option<PathBuf>,
    },
}

fn main() -> anyhow::Result<()> {
    let Some(command) = Cli::parse().command else {
        return gui::run();
    };
    match command {
        Command::Check { all, json } => check_command::run(all, json),
        Command::Download {
            names,
            all,
            major,
            directory,
        } => {
            let selection = Selection { names, all, major };
            download_command::run(&selection, directory)
        }
        Command::Install {
            names,
            all,
            major,
            yes,
        } => install_command::install(&Selection { names, all, major }, yes),
        Command::Backups => install_command::backups(),
        Command::Restore { name, yes } => install_command::restore(&name, yes),
        Command::Folder { directory } => download_command::folder(directory),
        Command::GogLoginWindow => login_window::run(),
        Command::Gog(command) => match command {
            GogCommand::Login => gog_commands::login(),
            GogCommand::Status => gog_commands::status(),
            GogCommand::Logout => gog_commands::logout(),
            GogCommand::Installers { product_id } => gog_commands::installers(product_id),
            GogCommand::Download {
                product_id,
                language,
                directory,
            } => gog_commands::download(product_id, &language, directory),
        },
    }
}

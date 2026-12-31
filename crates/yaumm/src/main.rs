//! Command line entry point of YaUMM.

mod check_command;
mod download_command;
mod gog_commands;
mod gui;
mod install_command;
mod login_window;
mod processing;
mod selection;
mod source_command;
mod tools;
mod wiring;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use selection::Selection;
use yaumm_core::{i18n, tr};

#[derive(Parser)]
#[command(name = "yaumm", version, about = tr!("Keeps the software on your Mac up to date", "Hält Programme auf dem Mac aktuell"))]
struct Cli {
    // Without a command the window opens.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = tr!("Shows available updates without changing anything", "Zeigt, wofür es Updates gibt, ohne etwas zu verändern"))]
    Check {
        #[arg(long, help = tr!("Also show software that is up to date", "Auch aktuelle Programme anzeigen"))]
        all: bool,
        #[arg(long, help = tr!("Print the complete result as JSON", "Vollständiges Ergebnis als JSON ausgeben"))]
        json: bool,
    },
    #[command(about = tr!("Downloads and verifies updates without installing them", "Lädt Updates in den Download-Ordner und prüft sie, ohne zu installieren"))]
    Download {
        #[arg(required_unless_present = "all", conflicts_with = "all", help = tr!("Names of the software, e.g. VLC or \"java 21\"", "Namen der Programme, z. B. VLC oder \"java 21\""))]
        names: Vec<String>,
        #[arg(long, help = tr!("All available updates except new major versions", "Alle verfügbaren Updates außer neuen Hauptversionen"))]
        all: bool,
        #[arg(long, requires = "all", help = tr!("Together with --all also download new major versions", "Zusammen mit --all auch neue Hauptversionen laden"))]
        major: bool,
        #[arg(long, help = tr!("Another target folder, just this once", "Einmalig ein anderer Zielordner"))]
        directory: Option<PathBuf>,
    },
    #[command(about = tr!("Downloads, verifies and installs updates after you confirm", "Lädt, prüft und installiert Updates nach deiner Bestätigung"))]
    Install {
        #[arg(required_unless_present = "all", conflicts_with = "all", help = tr!("Names or paths of the software", "Namen oder Pfade der Programme"))]
        names: Vec<String>,
        #[arg(long, help = tr!("All available updates except new major versions", "Alle verfügbaren Updates außer neuen Hauptversionen"))]
        all: bool,
        #[arg(long, requires = "all", help = tr!("Together with --all also install new major versions", "Zusammen mit --all auch neue Hauptversionen installieren"))]
        major: bool,
        #[arg(long, help = tr!("Install without asking; running apps are skipped", "Ohne Rückfrage installieren; laufende Programme werden übersprungen"))]
        yes: bool,
    },
    #[command(about = tr!("Lists the old versions that are kept", "Zeigt die aufgehobenen alten Versionen"))]
    Backups,
    #[command(about = tr!("Restores the version of an app that was replaced last", "Holt die zuletzt ersetzte Version eines Programms zurück"))]
    Restore {
        name: String,
        #[arg(long, help = tr!("Restore without asking", "Ohne Rückfrage zurückholen"))]
        yes: bool,
    },
    #[command(about = tr!("Shows or changes the download folder", "Zeigt oder ändert den Download-Ordner"))]
    Folder { directory: Option<PathBuf> },
    #[command(about = tr!("Shows or changes the sources that you assigned to apps", "Zeigt oder ändert die Quellen, die du Apps zugewiesen hast"))]
    Source {
        #[command(subcommand)]
        command: Option<SourceCommand>,
    },
    #[command(subcommand, about = tr!("GOG account and offline installers", "GOG-Konto und Offline-Installer"))]
    Gog(GogCommand),
    /// Opens the sign-in window and prints the login code (internal)
    #[command(name = login_window::SUBCOMMAND, hide = true)]
    GogLoginWindow,
}

#[derive(Subcommand)]
enum SourceCommand {
    #[command(about = tr!("Looks for updates of an app at another place from now on", "Sucht Updates einer App ab jetzt an einer anderen Stelle"))]
    Set {
        #[arg(help = tr!("Name or path of the app", "Name oder Pfad der App"))]
        name: String,
        #[arg(help = tr!("GitHub project (owner/project) or https address of a Sparkle feed", "GitHub-Projekt (besitzer/projekt) oder https-Adresse eines Sparkle-Feeds"))]
        source: String,
    },
    #[command(about = tr!("Goes back to the source that YaUMM finds itself", "Kehrt zu der Quelle zurück, die YaUMM selbst findet"))]
    Remove {
        #[arg(help = tr!("Name or path of the app", "Name oder Pfad der App"))]
        name: String,
    },
}

#[derive(Subcommand)]
enum GogCommand {
    #[command(about = tr!("Signs you in on GOG's web page", "Meldet dich auf der Webseite von GOG an"))]
    Login,
    #[command(about = tr!("Checks whether the stored sign-in is still valid", "Prüft, ob die gespeicherte Anmeldung noch gilt"))]
    Status,
    #[command(about = tr!("Removes the stored sign-in from this Mac", "Entfernt die gespeicherte Anmeldung von diesem Mac"))]
    Logout,
    #[command(about = tr!("Lists the Mac installers of a game", "Zeigt die Mac-Installer eines Spiels"))]
    Installers { product_id: u64 },
    #[command(about = tr!("Downloads the Mac installer of a game", "Lädt den Mac-Installer eines Spiels"))]
    Download {
        product_id: u64,
        #[arg(long, default_value = "en", help = tr!("Language of the installer", "Sprache des Installers"))]
        language: String,
        #[arg(long, help = tr!("Another target folder, just this once", "Einmalig ein anderer Zielordner"))]
        directory: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    // Broken settings must not keep the program from starting. Commands that
    // need them report the error themselves.
    let settings = wiring::settings().unwrap_or_default();
    i18n::set_current(settings.language.unwrap_or_else(wiring::system_language));
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", tr!("Error: {error}", "Fehler: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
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
        Command::Source { command } => match command {
            None => source_command::list(),
            Some(SourceCommand::Set { name, source }) => source_command::set(name, &source),
            Some(SourceCommand::Remove { name }) => source_command::remove(name),
        },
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

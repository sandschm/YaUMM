//! The window of YaUMM.

mod apps;
mod details;
mod menu;
mod model;
mod style;
mod symbols;
mod view;
#[cfg(test)]
mod view_tests;
mod worker;

use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::anyhow;
use eframe::egui;
use winit::platform::macos::EventLoopBuilderExtMacOS;
use yaumm_core::i18n::{self, Language};
use yaumm_core::settings::Settings;
use yaumm_core::tr;

use crate::wiring;
use apps::Apps;
use menu::{Command as MenuCommand, MenuBar};
use model::{Action, Activity, Event, Model, Page};
use worker::{Task, Worker};

const TITLE: &str = "YaUMM";
const SIZE: [f32; 2] = [1120.0, 720.0];
const MINIMUM_SIZE: [f32; 2] = [880.0, 500.0];

pub fn run() -> anyhow::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size(SIZE)
            .with_min_inner_size(MINIMUM_SIZE)
            // The sidebar reaches up to the buttons of the window.
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_icon(dock_icon()),
        // The menu bar of YaUMM replaces the one that would be there by default.
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_default_menu(false);
        })),
        ..Default::default()
    };
    let result = eframe::run_native(
        TITLE,
        options,
        Box::new(|creation| Ok(Box::new(Window::new(&creation.egui_ctx)?))),
    );
    result.map_err(|error| {
        anyhow!(tr!(
            "The window could not be opened: {error}",
            "Das Fenster ließ sich nicht öffnen: {error}"
        ))
    })
}

/// The app bundle brings its own icon, which macOS adapts to its style.
fn dock_icon() -> egui::IconData {
    let is_bundle = env::current_exe().is_ok_and(|exe| is_in_bundle(&exe));
    apps::own_icon().filter(|_| !is_bundle).unwrap_or_default()
}

fn is_in_bundle(executable: &Path) -> bool {
    executable
        .parent()
        .is_some_and(|folder| folder.ends_with("Contents/MacOS"))
}

struct Window {
    model: Model,
    apps: Apps,
    worker: Worker,
    menu: MenuBar,
    may_close: bool,
    context: egui::Context,
}

impl Window {
    fn new(context: &egui::Context) -> anyhow::Result<Self> {
        style::apply(context);
        let mut window = Self {
            model: Model::default(),
            apps: Apps::new(context),
            worker: Worker::start(context.clone()),
            menu: MenuBar::install(context.clone())?,
            may_close: false,
            context: context.clone(),
        };
        window.model.system_language = wiring::system_language();
        match wiring::settings() {
            Ok(settings) => window.model.settings = settings,
            Err(error) => window.model.apply(Event::Notice(error.to_string())),
        }
        style::set_theme(context, window.model.settings.theme);
        window.refresh_folders();
        // Checking changes nothing, so it can start right away.
        window.perform(Action::Check);
        Ok(window)
    }

    fn refresh_folders(&mut self) {
        match wiring::download_directory() {
            Ok(folder) => self.model.download_folder = folder,
            Err(error) => self.model.apply(Event::Notice(format!("{error}"))),
        }
        if let Ok(store) = wiring::backup_store() {
            store.folder().clone_into(&mut self.model.backup_folder);
        }
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::Check => {
                self.model.activity = Activity::Checking;
                self.worker.send(Task::Check);
            }
            Action::Process(mode, entries) => {
                self.model.start(&entries);
                self.worker.send(Task::Process(mode, entries));
            }
            Action::Stop => {
                self.model.stop();
                self.worker.stop();
            }
            Action::AnswerQuit(may_quit) => {
                self.model.quit_question = None;
                self.worker.answer(may_quit);
            }
            Action::Restore(backup) => {
                self.model.start(&[]);
                self.worker.send(Task::Restore(backup));
            }
            Action::SetSource(entry, source) => self.work_on(Task::SetSource(entry, source)),
            Action::GogLogin => self.work_on(Task::GogLogin),
            Action::GogStatus => self.work_on(Task::GogStatus),
            Action::GogLogout => self.work_on(Task::GogLogout),
            Action::ChooseFolder => self.choose_folder(),
            Action::SetLanguage(language) => self.set_language(language),
            Action::SetTheme(theme) => {
                self.change_settings(|settings| settings.theme = theme);
                style::set_theme(&self.context, theme);
            }
            Action::Open(path) => open(&path),
            Action::ShowInFinder(path) => reveal(&path),
            Action::OpenPage(address) => open(address),
        }
    }

    fn choose_from_menu(&mut self, command: MenuCommand, context: &egui::Context) {
        match command {
            MenuCommand::Show(page) => self.model.show(page, None),
            MenuCommand::Check if self.model.is_idle() => self.perform(Action::Check),
            MenuCommand::ChooseFolder if self.model.is_idle() => {
                self.perform(Action::ChooseFolder);
            }
            MenuCommand::Check | MenuCommand::ChooseFolder => {}
            MenuCommand::ShowDownloads => {
                self.perform(Action::Open(self.model.download_folder.clone()));
            }
            MenuCommand::Search => {
                if !matches!(self.model.page, Page::Updates | Page::Software) {
                    self.model.show(Page::Software, None);
                }
                self.model.wants_search_focus = true;
            }
            MenuCommand::Edit(edit) => edit.send_to(context),
            MenuCommand::Close => context.send_viewport_cmd(egui::ViewportCommand::Close),
            MenuCommand::OpenProjectPage => open(menu::PROJECT_PAGE),
            MenuCommand::OpenIssues => open(menu::ISSUES_PAGE),
            MenuCommand::OpenLicenses => open_licenses(),
        }
    }

    fn work_on(&mut self, task: Task) {
        self.model.start(&[]);
        self.worker.send(task);
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) {
        match wiring::change_settings(change) {
            Ok(settings) => self.model.settings = settings,
            Err(error) => self.model.apply(Event::Notice(error.to_string())),
        }
    }

    fn set_language(&mut self, language: Option<Language>) {
        self.change_settings(|settings| settings.language = language);
        i18n::set_current(language.unwrap_or(self.model.system_language));
        if let Err(error) = self.menu.rebuild() {
            self.model.apply(Event::Notice(error.to_string()));
        }
    }

    fn choose_folder(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title(tr!("Folder for downloads", "Ordner für Downloads"))
            .pick_folder()
        else {
            return;
        };
        self.change_settings(|settings| settings.download_directory = Some(folder));
        self.refresh_folders();
    }

    /// The first attempt to close waits for the current update.
    fn guard_closing(&mut self, context: &egui::Context) {
        let is_closing = context.input(|input| input.viewport().close_requested());
        let is_working = matches!(self.model.activity, Activity::Working { .. });
        if !is_closing || !is_working || self.may_close {
            return;
        }
        context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        self.may_close = true;
        self.perform(Action::Stop);
        self.model.notice = Some(tr!(
            "The current update is being finished. Closing again aborts it.",
            "Das laufende Update wird noch beendet. Erneutes Schließen bricht es ab."
        ));
    }
}

impl eframe::App for Window {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        let events: Vec<Event> = self.worker.events().collect();
        for event in events {
            if matches!(event, Event::Idle) {
                self.apps.refresh();
            }
            self.model.apply(event);
        }
        for command in self.menu.chosen() {
            self.choose_from_menu(command, context);
        }
        self.menu.set_idle(self.model.is_idle());
        if self.model.is_idle() {
            self.may_close = false;
        }
        self.guard_closing(context);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        for action in view::show(ui, &mut self.model, &mut self.apps) {
            self.perform(action);
        }
        if let Some(entry) = self.model.take_notes_request() {
            self.worker.find_notes(entry);
        }
    }
}

/// Without an app bundle, i.e. during development, there is no such file.
fn open_licenses() {
    match env::current_exe().ok().and_then(|exe| licenses_file(&exe)) {
        Some(file) => open(file),
        None => open(menu::LICENSE_PAGE),
    }
}

/// `packaging/bundle.sh` collects the texts of all libraries in this file.
fn licenses_file(executable: &Path) -> Option<PathBuf> {
    let contents = executable.parent()?.parent()?;
    Some(contents.join("Resources/Licenses.txt")).filter(|file| file.exists())
}

/// Selects a file or an app in Finder.
fn reveal(target: &Path) {
    let _ = Command::new("/usr/bin/open").arg("-R").arg(target).status();
}

/// Opens an app, a folder in Finder or a page in the browser.
fn open(target: impl AsRef<OsStr>) {
    // The folder may not exist yet. Then there is nothing to show.
    let _ = Command::new("/usr/bin/open").arg(target).status();
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn app_bundle_is_recognized() {
        let is_bundle = |path: &str| is_in_bundle(Path::new(path));
        assert!(is_bundle("/Applications/YaUMM.app/Contents/MacOS/yaumm"));
        assert!(!is_bundle("/project/target/debug/yaumm"));
    }

    #[test]
    fn licenses_are_found_inside_the_app() {
        let app = TempDir::new().unwrap();
        let executable = app.path().join("Contents/MacOS/yaumm");
        assert_eq!(licenses_file(&executable), None);
        let resources = app.path().join("Contents/Resources");
        fs::create_dir_all(&resources).unwrap();
        fs::write(resources.join("Licenses.txt"), "MIT").unwrap();
        assert_eq!(
            licenses_file(&executable),
            Some(resources.join("Licenses.txt"))
        );
    }
}

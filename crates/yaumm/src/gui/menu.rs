//! The menu bar at the top of the screen.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use eframe::egui::{self, Event, Key, Modifiers, ViewportCommand};
use muda::accelerator::{Accelerator, Code, Modifiers as MenuModifiers};
use muda::{
    AboutMetadata, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};

use super::model::Page;

const NAME: &str = "YaUMM";
const CREDITS: &str = "Yet another Update Manager for macOS\n\n\
    Entwickelt von\nSandro Schmidt\nund Claude (Anthropic)";
const COPYRIGHT: &str = "© 2026 Sandro Schmidt";
pub const PROJECT_PAGE: &str = "https://github.com/sandschm/YaUMM";
pub const LICENSE_PAGE: &str = "https://github.com/sandschm/YaUMM/blob/main/LICENSE";
pub const ISSUES_PAGE: &str = "https://github.com/sandschm/YaUMM/issues";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show(Page),
    Check,
    ShowDownloads,
    ChooseFolder,
    Search,
    Edit(Edit),
    Close,
    OpenProjectPage,
    OpenIssues,
    OpenLicenses,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Edit {
    /// Hands the command to the focused text field.
    pub fn send_to(self, context: &egui::Context) {
        match self {
            Self::Cut => context.send_viewport_cmd(ViewportCommand::RequestCut),
            Self::Copy => context.send_viewport_cmd(ViewportCommand::RequestCopy),
            Self::Paste => context.send_viewport_cmd(ViewportCommand::RequestPaste),
            Self::Undo => press(context, Key::Z, Modifiers::COMMAND),
            Self::Redo => press(context, Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
            Self::SelectAll => press(context, Key::A, Modifiers::COMMAND),
        }
    }
}

fn press(context: &egui::Context, key: Key, modifiers: Modifiers) {
    context.input_mut(|input| {
        input.events.push(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        });
    });
}

/// One entry that the app handles itself.
struct Entry {
    title: &'static str,
    command: Command,
    shortcut: Option<Accelerator>,
}

fn entry(title: &'static str, command: Command, key: Option<Code>) -> Entry {
    let shortcut = key.map(|key| Accelerator::new(MenuModifiers::META, key));
    Entry {
        title,
        command,
        shortcut,
    }
}

fn shifted(title: &'static str, command: Command, key: Code) -> Entry {
    let modifiers = MenuModifiers::META | MenuModifiers::SHIFT;
    Entry {
        title,
        command,
        shortcut: Some(Accelerator::new(modifiers, key)),
    }
}

pub struct MenuBar {
    // Dropping the menu would remove it from the screen.
    _menu: Menu,
    commands: Vec<(MenuId, Command)>,
    /// Only available while nothing else is going on.
    idle_items: Vec<MenuItem>,
    events: Receiver<MenuId>,
    is_idle: bool,
}

impl MenuBar {
    /// Must be called after the application has started.
    pub fn install(context: egui::Context) -> muda::Result<Self> {
        let mut builder = Builder::default();
        let menu = Menu::with_items(&[
            &builder.application_menu()?,
            &builder.file_menu()?,
            &builder.edit_menu()?,
            &builder.view_menu()?,
        ])?;
        let window = window_menu()?;
        let help = builder.help_menu()?;
        menu.append_items(&[&window, &help])?;
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        help.set_as_help_menu_for_nsapp();

        let (sender, events) = mpsc::channel();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            // Fails only while the window closes.
            let _ = sender.send(event.id);
            context.request_repaint();
        })));
        Ok(Self {
            _menu: menu,
            commands: builder.commands,
            idle_items: builder.idle_items,
            events,
            is_idle: true,
        })
    }

    pub fn chosen(&self) -> Vec<Command> {
        self.events
            .try_iter()
            .filter_map(|id| {
                let known = self.commands.iter().find(|(known, _)| *known == id);
                known.map(|(_, command)| *command)
            })
            .collect()
    }

    pub fn set_idle(&mut self, is_idle: bool) {
        if self.is_idle != is_idle {
            self.is_idle = is_idle;
            for item in &self.idle_items {
                item.set_enabled(is_idle);
            }
        }
    }
}

#[derive(Default)]
struct Builder {
    commands: Vec<(MenuId, Command)>,
    idle_items: Vec<MenuItem>,
}

impl Builder {
    fn item(&mut self, entry: Entry) -> MenuItem {
        let item = MenuItem::new(entry.title, true, entry.shortcut);
        self.commands.push((item.id().clone(), entry.command));
        if matches!(entry.command, Command::Check | Command::ChooseFolder) {
            self.idle_items.push(item.clone());
        }
        item
    }

    fn application_menu(&mut self) -> muda::Result<Submenu> {
        let about = AboutMetadata {
            name: Some(NAME.to_owned()),
            // Would otherwise repeat the version in brackets.
            version: Some(String::new()),
            short_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            copyright: Some(COPYRIGHT.to_owned()),
            credits: Some(CREDITS.to_owned()),
            ..AboutMetadata::default()
        };
        let settings = entry(
            "Einstellungen …",
            Command::Show(Page::Settings),
            Some(Code::Comma),
        );
        // Unlike the usual entry this one lets a running update finish.
        let quit = entry("YaUMM beenden", Command::Close, Some(Code::KeyQ));
        Submenu::with_items(
            NAME,
            true,
            &[
                &PredefinedMenuItem::about(Some("Über YaUMM"), Some(about)),
                &PredefinedMenuItem::separator(),
                &self.item(settings),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::services(Some("Dienste")),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::hide(Some("YaUMM ausblenden")),
                &PredefinedMenuItem::hide_others(Some("Andere ausblenden")),
                &PredefinedMenuItem::show_all(Some("Alle einblenden")),
                &PredefinedMenuItem::separator(),
                &self.item(quit),
            ],
        )
    }

    fn file_menu(&mut self) -> muda::Result<Submenu> {
        let check = entry("Erneut prüfen", Command::Check, Some(Code::KeyR));
        let show = shifted(
            "Download-Ordner im Finder zeigen",
            Command::ShowDownloads,
            Code::KeyD,
        );
        let choose = entry("Download-Ordner ändern …", Command::ChooseFolder, None);
        let close = entry("Fenster schließen", Command::Close, Some(Code::KeyW));
        Submenu::with_items(
            "Ablage",
            true,
            &[
                &self.item(check),
                &PredefinedMenuItem::separator(),
                &self.item(show),
                &self.item(choose),
                &PredefinedMenuItem::separator(),
                &self.item(close),
            ],
        )
    }

    fn edit_menu(&mut self) -> muda::Result<Submenu> {
        let undo = entry("Widerrufen", Command::Edit(Edit::Undo), Some(Code::KeyZ));
        let redo = shifted("Wiederholen", Command::Edit(Edit::Redo), Code::KeyZ);
        let cut = entry("Ausschneiden", Command::Edit(Edit::Cut), Some(Code::KeyX));
        let copy = entry("Kopieren", Command::Edit(Edit::Copy), Some(Code::KeyC));
        let paste = entry("Einsetzen", Command::Edit(Edit::Paste), Some(Code::KeyV));
        let all = entry(
            "Alles auswählen",
            Command::Edit(Edit::SelectAll),
            Some(Code::KeyA),
        );
        let search = entry("Suchen", Command::Search, Some(Code::KeyF));
        Submenu::with_items(
            "Bearbeiten",
            true,
            &[
                &self.item(undo),
                &self.item(redo),
                &PredefinedMenuItem::separator(),
                &self.item(cut),
                &self.item(copy),
                &self.item(paste),
                &self.item(all),
                &PredefinedMenuItem::separator(),
                &self.item(search),
            ],
        )
    }

    fn view_menu(&mut self) -> muda::Result<Submenu> {
        let pages = [
            ("Updates", Page::Updates, Code::Digit1),
            ("Alle Programme", Page::Software, Code::Digit2),
            ("Backups", Page::Backups, Code::Digit3),
            ("Protokoll", Page::Log, Code::Digit4),
        ]
        .map(|(title, page, key)| self.item(entry(title, Command::Show(page), Some(key))));
        let menu = Submenu::new("Darstellung", true);
        let pages: Vec<&dyn IsMenuItem> = pages.iter().map(|page| page as _).collect();
        menu.append_items(&pages)?;
        menu.append_items(&[
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::fullscreen(Some("Vollbildmodus")),
        ])?;
        Ok(menu)
    }

    fn help_menu(&mut self) -> muda::Result<Submenu> {
        let project = entry("YaUMM auf GitHub", Command::OpenProjectPage, None);
        let issues = entry("Problem melden", Command::OpenIssues, None);
        let licenses = entry("Lizenzen", Command::OpenLicenses, None);
        Submenu::with_items(
            "Hilfe",
            true,
            &[
                &self.item(project),
                &self.item(issues),
                &PredefinedMenuItem::separator(),
                &self.item(licenses),
            ],
        )
    }
}

fn window_menu() -> muda::Result<Submenu> {
    Submenu::with_items(
        "Fenster",
        true,
        &[
            &PredefinedMenuItem::minimize(Some("Im Dock ablegen")),
            &PredefinedMenuItem::maximize(Some("Zoomen")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::bring_all_to_front(Some("Alle nach vorne bringen")),
        ],
    )
}

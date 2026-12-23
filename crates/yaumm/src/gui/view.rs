//! Draws the model and collects what the user wants to do.

use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::{
    self, Align, Button, CentralPanel, Checkbox, Color32, Frame, Id, Key, Label, Layout, Modal,
    Panel, ProgressBar, RichText, ScrollArea, TextEdit, TextWrapMode, Ui, vec2,
};
use yaumm_core::check::{CheckEntry, SourceKind, UpdateStatus};
use yaumm_core::i18n::Language;
use yaumm_core::settings::Theme;
use yaumm_core::tr;

use super::model::{
    Action, Activity, GROUPS, Item, ItemState, Mode, Model, Page, opens_other_program,
};
use super::style;

const SIDEBAR_WIDTH: f32 = 168.0;
const NAME_WIDTH: f32 = 250.0;
const VERSION_WIDTH: f32 = 250.0;
const ROW_HEIGHT: f32 = 26.0;
const DIALOG_WIDTH: f32 = 400.0;
const DIALOG_MARGIN: f32 = 20.0;
const MEBIBYTE: u64 = 1024 * 1024;

pub fn show(ui: &mut Ui, model: &mut Model) -> Vec<Action> {
    let mut actions = Vec::new();
    Panel::left("navigation")
        .exact_size(SIDEBAR_WIDTH)
        .resizable(false)
        .show(ui, |ui| navigation(ui, model));
    if model.page == Page::Updates {
        Panel::bottom("actions").show(ui, |ui| action_bar(ui, model, &mut actions));
    }
    CentralPanel::default().show(ui, |ui| {
        if let Some(notice) = model.notice.clone() {
            notice_bar(ui, model, &notice);
        }
        match model.page {
            Page::Updates | Page::Software => software(ui, model, &mut actions),
            Page::Backups => backups(ui, model, &mut actions),
            Page::Settings => settings(ui, model, &mut actions),
            Page::Log => log(ui, model),
        }
    });
    dialogs(ui, model, &mut actions);
    actions
}

fn navigation(ui: &mut Ui, model: &mut Model) {
    ui.add_space(14.0);
    ui.heading("YaUMM");
    ui.add_space(10.0);
    let updates = match model.outdated_count() {
        0 => "Updates".to_owned(),
        count => tr!("Updates ({count})", "Updates ({count})"),
    };
    for (page, title) in [
        (Page::Updates, updates),
        (Page::Software, tr!("All software", "Alle Programme")),
        (Page::Backups, "Backups".to_owned()),
        (Page::Settings, tr!("Settings", "Einstellungen")),
        (Page::Log, tr!("Log", "Protokoll")),
    ] {
        let is_current = model.page == page;
        let button = Button::selectable(is_current, title)
            .min_size(vec2(ui.available_width(), 30.0))
            .right_text("");
        if ui.add(button).clicked() {
            model.page = page;
        }
    }
}

fn notice_bar(ui: &mut Ui, model: &mut Model, notice: &str) {
    Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr!("Close", "Schließen")).clicked() {
                    model.notice = None;
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(notice).wrap());
                });
            });
        });
    });
    ui.add_space(4.0);
}

fn title_row(ui: &mut Ui, title: &str, add_controls: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.heading(title);
        ui.with_layout(Layout::right_to_left(Align::Center), add_controls);
    });
    ui.add_space(8.0);
}

fn software(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let title = if model.page == Page::Updates {
        "Updates".to_owned()
    } else {
        tr!("All software", "Alle Programme")
    };
    title_row(ui, &title, |ui| {
        if ui
            .add_enabled(
                model.is_idle(),
                Button::new(tr!("Check again", "Erneut prüfen")),
            )
            .clicked()
        {
            actions.push(Action::Check);
        }
        let search = TextEdit::singleline(&mut model.search)
            .hint_text(tr!("Search", "Suchen"))
            .desired_width(180.0);
        let search = ui.add(search);
        if std::mem::take(&mut model.wants_search_focus) {
            search.request_focus();
        }
    });
    if model.activity == Activity::Checking {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(tr!(
                "Checking installed software …",
                "Installierte Programme werden geprüft …"
            ));
        });
        ui.add_space(6.0);
    }
    let groups: Vec<(SourceKind, Vec<usize>)> = GROUPS
        .iter()
        .map(|group| (*group, model.visible(*group)))
        .filter(|(_, items)| !items.is_empty())
        .collect();
    if groups.is_empty() {
        empty_state(ui, model);
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (source, items) in groups {
            group(ui, model, source, &items, actions);
        }
        ui.add_space(12.0);
    });
}

fn empty_state(ui: &mut Ui, model: &Model) {
    let text = if model.activity == Activity::Checking {
        return;
    } else if !model.search.trim().is_empty() {
        tr!(
            "No software matches the search.",
            "Kein Programm passt zur Suche."
        )
    } else if model.was_checked {
        tr!(
            "Everything is up to date.",
            "Alles ist auf dem neuesten Stand."
        )
    } else {
        tr!(
            "There is no result yet.",
            "Es liegt noch kein Ergebnis vor."
        )
    };
    ui.add_space(60.0);
    ui.vertical_centered(|ui| ui.label(text));
}

fn group(
    ui: &mut Ui,
    model: &mut Model,
    source: SourceKind,
    items: &[usize],
    actions: &mut Vec<Action>,
) {
    let is_idle = model.is_idle();
    // Command line tools are numerous and rarely looked at one by one.
    let is_open = source != SourceKind::HomebrewFormula || !model.search.trim().is_empty();
    let id = Id::unique(("group", source, model.page == Page::Updates));
    CollapsingState::load_with_default_open(ui.ctx(), id, is_open)
        .show_header(ui, |ui| {
            ui.label(RichText::new(group_title(source)).strong());
            ui.label(RichText::new(items.len().to_string()).weak());
            // Also tells what is selected in a closed group.
            let is_selected = |index: &&usize| {
                let item = &model.items[**index];
                item.is_selected && item.is_outdated()
            };
            let selected = items.iter().filter(is_selected).count();
            if selected > 0 {
                ui.label(RichText::new(tr!("{selected} selected", "{selected} ausgewählt")).weak());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if model.page != Page::Updates {
                    return;
                }
                if opens_other_program(source) {
                    let button = Button::new(tr!("Open {}", "{} öffnen", group_title(source)));
                    let entry = items.iter().map(|index| &model.items[*index].entry);
                    let entry = entry.into_iter().next().cloned();
                    if ui.add_enabled(is_idle, button).clicked()
                        && let Some(entry) = entry
                    {
                        actions.push(Action::Process(Mode::Install, vec![entry]));
                    }
                } else {
                    selection_buttons(ui, model, source, items);
                }
            });
        })
        .body(|ui| {
            for index in items {
                row(ui, &mut model.items[*index], is_idle);
            }
        });
    ui.add_space(4.0);
}

fn selection_buttons(ui: &mut Ui, model: &mut Model, source: SourceKind, items: &[usize]) {
    let title = group_title(source);
    for (text, is_selected) in [(tr!("None", "Keine"), false), (tr!("All", "Alle"), true)] {
        let response = ui.add_enabled(model.is_idle(), Button::new(&text).small());
        response.widget_info(|| {
            let label = tr!("{title}: Select {text}", "{title}: {text} auswählen");
            egui::WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        if response.clicked() {
            for index in items {
                let item = &mut model.items[*index];
                item.is_selected = is_selected && item.is_outdated();
            }
        }
    }
}

fn group_title(source: SourceKind) -> String {
    match source {
        SourceKind::Catalog => "Apps".to_owned(),
        SourceKind::HomebrewFormula => tr!("Homebrew tools", "Homebrew-Werkzeuge"),
        other => other.to_string(),
    }
}

fn row(ui: &mut Ui, item: &mut Item, is_idle: bool) {
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
        column(ui, NAME_WIDTH, |ui| {
            let name = if item.is_outdated() && !opens_other_program(item.entry.source) {
                let checkbox = Checkbox::new(&mut item.is_selected, item.entry.name.as_str());
                ui.add_enabled(is_idle, checkbox)
            } else {
                ui.add_space(24.0);
                ui.label(&item.entry.name)
            };
            // The same app can be installed in two places.
            if let Some(path) = &item.entry.path {
                name.on_hover_text(path.display().to_string());
            }
        });
        column(ui, VERSION_WIDTH, |ui| versions(ui, item));
        state(ui, item);
    });
}

fn column(ui: &mut Ui, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(width, ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            add_contents(ui);
        },
    );
}

fn versions(ui: &mut Ui, item: &Item) {
    let installed = item.entry.installed.as_deref().unwrap_or("–");
    match &item.entry.status {
        UpdateStatus::Outdated { latest, .. } => {
            ui.label(format!("{installed}  →  {latest}"));
        }
        _ => {
            ui.label(installed);
        }
    }
}

fn state(ui: &mut Ui, item: &Item) {
    let theme = ui.theme();
    let coloured = |ui: &mut Ui, text: &str, colour: Color32| {
        ui.add(Label::new(RichText::new(text).color(colour)).truncate())
            .on_hover_text(text);
    };
    match &item.state {
        ItemState::Waiting => {
            ui.weak(tr!("Waiting", "Wartet"));
        }
        ItemState::Running(None) => {
            ui.spinner();
            ui.label(tr!("In progress …", "Läuft …"));
        }
        ItemState::Running(Some(progress)) => match progress.total {
            // Loading is done; what follows has no measurable progress.
            Some(total) if progress.received >= total => {
                ui.spinner();
                ui.label(tr!(
                    "Verifying and installing …",
                    "Wird geprüft und installiert …"
                ));
            }
            Some(total) => {
                #[expect(clippy::cast_precision_loss, reason = "only a rough display")]
                let share = progress.received as f32 / total.max(1) as f32;
                let text = tr!(
                    "{} of {} MB",
                    "{} von {} MB",
                    progress.received / MEBIBYTE,
                    total / MEBIBYTE
                );
                ui.add(ProgressBar::new(share).text(text).desired_width(180.0));
            }
            None => {
                ui.spinner();
                ui.label(tr!(
                    "{} MB loaded",
                    "{} MB geladen",
                    progress.received / MEBIBYTE
                ));
            }
        },
        ItemState::Done(text) => coloured(ui, text, style::success(theme)),
        ItemState::Failed(text) => coloured(ui, text, style::error(theme)),
        ItemState::Untouched => match &item.entry.status {
            UpdateStatus::Outdated { major: true, .. } => {
                coloured(
                    ui,
                    &tr!("New major version", "Neue Hauptversion"),
                    style::warning(theme),
                );
            }
            UpdateStatus::Outdated { .. } => {}
            UpdateStatus::UpToDate => {
                ui.weak(tr!("Up to date", "Aktuell"));
            }
            UpdateStatus::Discontinued => coloured(
                ui,
                &tr!("No longer offered", "Wird nicht mehr angeboten"),
                style::warning(theme),
            ),
            UpdateStatus::Unknown { reason } => {
                let reason = reason.to_string();
                ui.weak(&reason).on_hover_text(&reason);
            }
        },
    }
}

fn action_bar(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if let Activity::Working {
            done,
            total,
            is_stopping,
        } = model.activity
        {
            working_bar(ui, done, total, is_stopping, actions);
            return;
        }
        let count = model.selected().count();
        ui.label(tr!(
            "{count} selected in total",
            "Insgesamt {count} ausgewählt"
        ));
        let clear = Button::new(tr!("Clear selection", "Auswahl aufheben")).small();
        if count > 0 && ui.add_enabled(model.is_idle(), clear).clicked() {
            model.clear_selection();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let can_start = count > 0 && model.is_idle();
            let install =
                Button::new(RichText::new(tr!("Install", "Installieren")).color(Color32::WHITE))
                    .fill(style::accent(ui.theme()));
            if ui.add_enabled(can_start, install).clicked() {
                model.asks_for_installation = true;
            }
            if ui
                .add_enabled(
                    can_start,
                    Button::new(tr!("Download only", "Nur herunterladen")),
                )
                .clicked()
            {
                let entries =
                    selected_entries(model, |source| source != SourceKind::HomebrewFormula);
                if entries.is_empty() {
                    model.notice = Some(tr!(
                        "Homebrew tools cannot be downloaded to the folder.",
                        "Homebrew-Werkzeuge lassen sich nicht in den Ordner laden."
                    ));
                } else {
                    actions.push(Action::Process(Mode::Download, entries));
                }
            }
        });
    });
    ui.add_space(8.0);
}

fn working_bar(
    ui: &mut Ui,
    done: usize,
    total: usize,
    is_stopping: bool,
    actions: &mut Vec<Action>,
) {
    ui.spinner();
    if total == 0 {
        ui.label(tr!("Please wait …", "Bitte warten …"));
        return;
    }
    ui.label(tr!("{done} of {total} done", "{done} von {total} erledigt"));
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if is_stopping {
            ui.label(tr!(
                "Stops after the current update",
                "Hält nach dem laufenden Update an"
            ));
        } else if ui
            .button(tr!("Stop after this update", "Nach diesem Update anhalten"))
            .clicked()
        {
            actions.push(Action::Stop);
        }
    });
}

fn selected_entries(model: &Model, accepts: impl Fn(SourceKind) -> bool) -> Vec<CheckEntry> {
    // In the order of the window, so that the user can follow.
    GROUPS
        .iter()
        .filter(|group| accepts(**group))
        .flat_map(|group| {
            model
                .selected()
                .filter(move |item| item.entry.source == *group)
        })
        .map(|item| item.entry.clone())
        .collect()
}

fn backups(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    title_row(ui, "Backups", |ui| {
        if ui
            .button(tr!("Show in Finder", "Im Finder zeigen"))
            .clicked()
        {
            actions.push(Action::ShowInFinder(model.backup_folder.clone()));
        }
    });
    let mut hint = tr!(
        "Replaced apps stay here until you delete them yourself.",
        "Ersetzte Apps bleiben hier, bis du sie selbst löschst."
    );
    if let Some(tools) = model.tools.names() {
        hint += &tr!(
            " Updates through {tools} have no backups here.",
            " Für Updates über {tools} gibt es hier keine Backups."
        );
    }
    ui.label(hint);
    ui.add_space(8.0);
    if model.backups.is_empty() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(tr!(
                "No old versions are kept.",
                "Es sind keine alten Versionen aufgehoben."
            ))
        });
        return;
    }
    let is_idle = model.is_idle();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for backup in model.backups.clone() {
            ui.horizontal(|ui| {
                ui.set_min_height(ROW_HEIGHT);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                column(ui, NAME_WIDTH, |ui| {
                    ui.label(backup.name());
                });
                column(ui, VERSION_WIDTH, |ui| {
                    ui.label(backup.version().unwrap_or("–"));
                });
                if ui
                    .add_enabled(is_idle, Button::new(tr!("Restore", "Zurückholen")))
                    .clicked()
                {
                    model.asks_for_restore = Some(backup);
                }
            });
        }
    });
}

fn settings(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    title_row(ui, &tr!("Settings", "Einstellungen"), |_| {});
    ui.label(RichText::new(tr!("Folder for downloads", "Ordner für Downloads")).strong());
    ui.label(model.download_folder.display().to_string());
    ui.horizontal(|ui| {
        if ui
            .add_enabled(model.is_idle(), Button::new(tr!("Change …", "Ändern …")))
            .clicked()
        {
            actions.push(Action::ChooseFolder);
        }
        if ui
            .button(tr!("Show in Finder", "Im Finder zeigen"))
            .clicked()
        {
            actions.push(Action::ShowInFinder(model.download_folder.clone()));
        }
    });
    ui.add_space(20.0);
    ui.label(RichText::new(tr!("Language", "Sprache")).strong());
    ui.horizontal(|ui| {
        let system = tr!("System ({})", "System ({})", model.system_language.name());
        let languages = Language::ALL.map(|language| (language.name().to_owned(), Some(language)));
        for (title, language) in std::iter::once((system, None)).chain(languages) {
            if choice(ui, model.settings.language == language, title) {
                actions.push(Action::SetLanguage(language));
            }
        }
    });
    ui.add_space(20.0);
    ui.label(RichText::new(tr!("Appearance", "Erscheinungsbild")).strong());
    ui.horizontal(|ui| {
        for (title, theme) in [
            (tr!("System", "System"), Theme::System),
            (tr!("Light", "Hell"), Theme::Light),
            (tr!("Dark", "Dunkel"), Theme::Dark),
        ] {
            if choice(ui, model.settings.theme == theme, title) {
                actions.push(Action::SetTheme(theme));
            }
        }
    });
    if model.has_gog_games() {
        gog_account(ui, model, actions);
    }
}

/// One of several options. Returns whether it was newly chosen.
fn choice(ui: &mut Ui, is_current: bool, title: String) -> bool {
    ui.radio(is_current, title).clicked() && !is_current
}

fn gog_account(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    ui.add_space(20.0);
    ui.label(RichText::new(tr!("GOG account", "GOG-Konto")).strong());
    ui.label(tr!(
        "Only needed to download games. You sign in on GOG's own web page. YaUMM \
         only stores a token in the keychain and never sees your password.",
        "Nur zum Herunterladen von Spielen nötig. Du meldest dich auf der Webseite \
         von GOG an. YaUMM speichert nur ein Token im Schlüsselbund, dein Passwort \
         sieht es nicht."
    ));
    ui.horizontal(|ui| {
        for (title, action) in [
            (tr!("Sign in …", "Anmelden …"), Action::GogLogin),
            (tr!("Check sign-in", "Anmeldung prüfen"), Action::GogStatus),
            (tr!("Sign out", "Abmelden"), Action::GogLogout),
        ] {
            if ui
                .add_enabled(model.is_idle(), Button::new(title))
                .clicked()
            {
                actions.push(action);
            }
        }
    });
}

fn log(ui: &mut Ui, model: &Model) {
    title_row(ui, &tr!("Log", "Protokoll"), |ui| {
        if ui
            .add_enabled(!model.log.is_empty(), Button::new(tr!("Copy", "Kopieren")))
            .clicked()
        {
            ui.copy_text(model.log.join("\n"));
        }
    });
    if model.log.is_empty() {
        ui.label(tr!(
            "This is where YaUMM reports what it does during updates.",
            "Hier erscheint, was YaUMM bei Updates macht."
        ));
        return;
    }
    let height = ui.text_style_height(&egui::TextStyle::Monospace);
    ScrollArea::both()
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show_rows(ui, height, model.log.len(), |ui, rows| {
            for line in &model.log[rows] {
                ui.add(Label::new(RichText::new(line).monospace()).extend());
            }
        });
}

fn dialogs(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    if let Some(app) = model.quit_question.clone() {
        let title = tr!("{app} is running", "{app} läuft gerade");
        let text = tr!(
            "The app has to quit before it can be updated. You can save open documents \
             as usual.",
            "Zum Aktualisieren muss die App beendet werden. Ungesicherte Dokumente \
             kannst du dabei wie gewohnt sichern."
        );
        match dialog(
            ui,
            &title,
            &text,
            &tr!("Quit", "Beenden"),
            &tr!("Skip", "Überspringen"),
        ) {
            Some(answer) => actions.push(Action::AnswerQuit(answer)),
            None => return,
        }
    }
    if model.asks_for_installation {
        let entries = selected_entries(model, |_| true);
        let major = model.selected().filter(|item| item.is_major()).count();
        let mut text = tr!(
            "Apps are replaced by the verified new version, the old one is kept as a \
             backup. For some the macOS installer opens.",
            "Apps werden durch die geprüfte neue Version ersetzt, die alte bleibt als \
             Backup. Für manche öffnet sich der Installer von macOS."
        );
        if let Some(tools) = model.tools.names() {
            text += &tr!(
                " Updates through {tools} have no backup.",
                " Updates über {tools} haben kein Backup."
            );
        }
        if major > 0 {
            text += &tr!(
                "\n\nThis includes new major versions ({major}). They may require a new \
                 license.",
                "\n\nDarunter sind neue Hauptversionen ({major}). Sie können eine neue \
                 Lizenz kosten."
            );
        }
        let title = match entries.len() {
            1 => tr!("Update {}?", "{} aktualisieren?", entries[0].name),
            count => tr!("Install {count} updates?", "{count} Updates installieren?"),
        };
        match dialog(
            ui,
            &title,
            &text,
            &tr!("Install now", "Jetzt installieren"),
            &tr!("Cancel", "Abbrechen"),
        ) {
            Some(true) => {
                model.asks_for_installation = false;
                actions.push(Action::Process(Mode::Install, entries));
            }
            Some(false) => model.asks_for_installation = false,
            None => {}
        }
    }
    if let Some(backup) = model.asks_for_restore.clone() {
        let version = backup.version().unwrap_or("–");
        let title = tr!(
            "Restore {} {version}?",
            "{} {version} zurückholen?",
            backup.name()
        );
        let text = tr!(
            "The current version becomes a backup itself. If the newer version has \
             already converted your data, the old one may no longer be able to read it.",
            "Die jetzige Version wird dabei selbst zum Backup. Hat die neuere Version \
             deine Daten schon umgestellt, kann die alte sie vielleicht nicht mehr lesen."
        );
        match dialog(
            ui,
            &title,
            &text,
            &tr!("Restore", "Zurückholen"),
            &tr!("Cancel", "Abbrechen"),
        ) {
            Some(true) => {
                model.asks_for_restore = None;
                actions.push(Action::Restore(backup));
            }
            Some(false) => model.asks_for_restore = None,
            None => {}
        }
    }
}

/// Returns the answer as soon as there is one. Escape means no.
fn dialog(ui: &Ui, title: &str, text: &str, yes: &str, no: &str) -> Option<bool> {
    let mut answer = None;
    let frame = Frame::popup(ui.style()).inner_margin(DIALOG_MARGIN);
    Modal::new(Id::unique(("dialog", title)))
        .frame(frame)
        .show(ui.ctx(), |ui| {
            ui.set_width(DIALOG_WIDTH);
            ui.label(RichText::new(title).size(16.0).strong());
            ui.add_space(6.0);
            ui.label(text);
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let confirm = Button::new(RichText::new(yes).color(Color32::WHITE))
                    .fill(style::accent(ui.theme()));
                if ui.add(confirm).clicked() {
                    answer = Some(true);
                }
                if ui.button(no).clicked() || ui.input(|input| input.key_pressed(Key::Escape)) {
                    answer = Some(false);
                }
            });
        });
    answer
}

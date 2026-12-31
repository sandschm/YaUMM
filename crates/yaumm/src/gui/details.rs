//! Shows everything about the chosen software next to the list.

use std::path::Path;

use eframe::egui::{
    Align, Button, Frame, Label, Layout, Response, RichText, ScrollArea, Sense, Ui, vec2,
};
use yaumm_core::check::{SourceKind, UpdateStatus};
use yaumm_core::releases::{Block, ReleaseNotes};
use yaumm_core::tr;

use super::apps::Apps;
use super::model::{Action, Item, ItemState, Model, Notes, SourceEditor, opens_other_program};
use super::view::{group_title, icon, labelled, primary_button, source_dot, state_text, versions};
use super::{style, symbols};

const ICON_SIZE: f32 = 64.0;
const NAME_COLUMN: f32 = 84.0;
const NOTES_SIZE: f32 = 13.0;
/// More would push everything below out of sight.
const FOLDED_BLOCKS: usize = 10;

pub fn show(ui: &mut Ui, model: &mut Model, apps: &mut Apps, actions: &mut Vec<Action>) {
    let Some(item) = model.chosen_item().cloned() else {
        return;
    };
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if head(ui, &item, apps) {
            model.chosen = None;
        }
        ui.add_space(10.0);
        buttons(ui, model, &item, actions);
        ui.add_space(6.0);
        description(ui, model, &item, actions);
        update(ui, model, &item);
        notes(ui, model, &item, actions);
        if let Some(path) = &item.entry.path {
            app(ui, apps, path);
        }
        backups(ui, model, &item);
        ui.add_space(12.0);
    });
}

/// Returns whether the user wants to close the details.
fn head(ui: &mut Ui, item: &Item, apps: &mut Apps) -> bool {
    let mut is_closed = false;
    ui.horizontal_top(|ui| {
        icon(ui, apps, &item.entry, ICON_SIZE);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), ICON_SIZE),
            Layout::right_to_left(Align::Min),
            |ui| {
                is_closed = close_button(ui).clicked();
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    let name = style::bold(&item.entry.name).size(17.0);
                    ui.add(Label::new(name).wrap());
                    ui.add(Label::new(versions(ui, item, 13.0)).wrap());
                });
            },
        );
    });
    is_closed
}

fn close_button(ui: &mut Ui) -> Response {
    let (area, response) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
    let color = if response.hovered() || response.has_focus() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    symbols::paint_cross(ui.painter(), area.center(), color);
    labelled(response, &tr!("Close details", "Details schließen"))
}

fn buttons(ui: &mut Ui, model: &mut Model, item: &Item, actions: &mut Vec<Action>) {
    let is_idle = model.is_idle();
    ui.horizontal_wrapped(|ui| {
        if item.is_outdated() {
            let is_other = opens_other_program(item.entry.source);
            let title = if is_other {
                tr!("Open {}", "{} öffnen", group_title(item.entry.source))
            } else {
                tr!("Update", "Aktualisieren")
            };
            if ui
                .add_enabled(is_idle, primary_button(ui, &title))
                .clicked()
            {
                model.ask_for_update(&item.entry, actions);
            }
        }
        if let Some(path) = &item.entry.path {
            if ui.button(tr!("Open app", "App öffnen")).clicked() {
                actions.push(Action::Open(path.clone()));
            }
            if ui
                .button(tr!("Show in Finder", "Im Finder zeigen"))
                .clicked()
            {
                actions.push(Action::ShowInFinder(path.clone()));
            }
        }
    });
}

fn description(ui: &mut Ui, model: &Model, item: &Item, actions: &mut Vec<Action>) {
    let Some(description) = model.description(&item.entry) else {
        return;
    };
    if let Some(summary) = &description.summary {
        ui.add_space(6.0);
        ui.add(Label::new(summary).wrap());
    }
    if let Some(homepage) = &description.homepage
        && ui
            .link(tr!("Website of the publisher", "Webseite des Herstellers"))
            .on_hover_text(homepage)
            .clicked()
    {
        actions.push(Action::OpenPage(homepage.clone()));
    }
}

fn update(ui: &mut Ui, model: &mut Model, item: &Item) {
    let entry = &item.entry;
    card(ui, &tr!("Overview", "Übersicht"), |ui| {
        let (text, colour) = state_text(ui.theme(), item);
        let text = match (&item.state, &entry.status) {
            // The list has no room for this explanation.
            (ItemState::Untouched, UpdateStatus::Outdated { major: true, .. }) => tr!(
                "New major version. It may require a new license.",
                "Neue Hauptversion. Sie kann eine neue Lizenz kosten."
            ),
            (ItemState::Untouched, UpdateStatus::Outdated { .. }) => {
                tr!("Update available", "Update verfügbar")
            }
            _ => text,
        };
        fact(ui, &tr!("Status", "Status"), |ui| {
            let text = RichText::new(text);
            let text = match colour {
                Some(colour) => text.color(colour),
                None => text,
            };
            ui.add(Label::new(text).wrap());
        });
        fact(ui, &tr!("Source", "Quelle"), |ui| {
            source_dot(ui, entry.source);
            let title = match entry.source {
                SourceKind::Catalog => tr!("Homebrew catalog", "Homebrew-Katalog"),
                source => group_title(source),
            };
            ui.add(Label::new(title).wrap());
        });
        if let Some(package) = &entry.package {
            fact(ui, &tr!("Package", "Paket"), |ui| {
                ui.add(Label::new(package).wrap());
            });
        }
        if entry.source.is_replaceable() && entry.path.is_some() {
            ui.add_space(4.0);
            let button = Button::new(tr!("Change source …", "Quelle ändern …"));
            if ui.add_enabled(model.is_idle(), button).clicked() {
                model.source_editor = Some(SourceEditor::new(entry.clone()));
            }
        } else if entry.source != SourceKind::None {
            ui.add_space(2.0);
            let title = group_title(entry.source);
            ui.weak(tr!(
                "Managed by {title}, so the source is fixed.",
                "Wird von {title} verwaltet, die Quelle steht daher fest."
            ));
        }
    });
}

fn notes(ui: &mut Ui, model: &mut Model, item: &Item, actions: &mut Vec<Action>) {
    let entry = &item.entry;
    let Some(notes) = model.notes_of(entry).cloned() else {
        return;
    };
    let title = match &notes {
        Notes::Found(notes) => tr!("What's new in {}", "Neu in {}", notes.version),
        _ => tr!("What's new", "Was ist neu"),
    };
    card(ui, &title, |ui| match notes {
        Notes::Loading => {
            ui.weak(tr!("Loading …", "Wird geladen …"));
        }
        Notes::Missing => {
            ui.weak(tr!(
                "YaUMM found no release notes for this app.",
                "Für diese App hat YaUMM keine Versionshinweise gefunden."
            ));
        }
        Notes::Failed(error) => {
            ui.add(Label::new(error).wrap());
            if ui.button(tr!("Try again", "Erneut versuchen")).clicked() {
                model.forget_notes(entry);
            }
        }
        Notes::Found(notes) => {
            let is_unfolded = model.unfolded_notes.as_ref() == Some(entry);
            if release_notes(ui, &notes, is_unfolded, actions) {
                model.unfolded_notes = Some(entry.clone());
            }
        }
    });
}

/// Returns whether the user wants to see everything.
fn release_notes(
    ui: &mut Ui,
    notes: &ReleaseNotes,
    is_unfolded: bool,
    actions: &mut Vec<Action>,
) -> bool {
    if notes.blocks.is_empty() {
        ui.weak(tr!(
            "The notes can only be read in the browser.",
            "Die Hinweise lassen sich nur im Browser lesen."
        ));
    }
    // A button for one or two more lines would only be in the way.
    let is_folded = !is_unfolded && notes.blocks.len() > FOLDED_BLOCKS + 2;
    let mut count = if is_folded {
        FOLDED_BLOCKS
    } else {
        notes.blocks.len()
    };
    if is_folded && matches!(notes.blocks[count - 1], Block::Heading(_)) {
        count -= 1;
    }
    for (index, block) in notes.blocks[..count].iter().enumerate() {
        show_block(ui, block, index == 0);
    }
    let mut wants_all = false;
    ui.horizontal_wrapped(|ui| {
        if is_folded {
            wants_all = ui.link(tr!("Show more", "Mehr anzeigen")).clicked();
        }
        if let Some(page) = &notes.page
            && ui
                .link(tr!("Read in the browser", "Im Browser lesen"))
                .on_hover_text(page)
                .clicked()
        {
            actions.push(Action::OpenPage(page.clone()));
        }
    });
    wants_all
}

fn show_block(ui: &mut Ui, block: &Block, is_first: bool) {
    let text = |text: &str| RichText::new(text).size(NOTES_SIZE);
    match block {
        Block::Heading(title) => {
            if !is_first {
                ui.add_space(4.0);
            }
            ui.add(Label::new(style::bold(title).size(NOTES_SIZE)).wrap());
        }
        Block::Paragraph(content) => {
            ui.add(Label::new(text(content)).wrap());
        }
        Block::Point {
            depth,
            text: content,
        } => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for _ in 0..*depth {
                    ui.add_space(12.0);
                }
                ui.label(text("•").weak());
                ui.add(Label::new(text(content)).wrap());
            });
        }
    }
}

fn app(ui: &mut Ui, apps: &mut Apps, path: &Path) {
    let facts = apps.facts(path);
    card(ui, "App", |ui| {
        let unknown = || tr!("Unknown", "Unbekannt");
        let (publisher, bundle_id) = match facts {
            Some(facts) => (
                facts.publisher.unwrap_or_else(unknown),
                facts.bundle_id.unwrap_or_else(unknown),
            ),
            None => ("…".to_owned(), "…".to_owned()),
        };
        for (name, value) in [
            (tr!("Signed by", "Signiert von"), publisher),
            (tr!("Identifier", "Kennung"), bundle_id),
            (tr!("Location", "Ort"), path.display().to_string()),
        ] {
            fact(ui, &name, |ui| {
                ui.add(Label::new(value).wrap());
            });
        }
    });
}

fn backups(ui: &mut Ui, model: &mut Model, item: &Item) {
    let backups = model.backups_of(&item.entry);
    if backups.is_empty() {
        return;
    }
    let is_idle = model.is_idle();
    card(ui, &tr!("Old versions", "Alte Versionen"), |ui| {
        for backup in backups {
            ui.horizontal(|ui| {
                let version = backup.version().unwrap_or("–").to_owned();
                ui.label(&version);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = Button::new(tr!("Restore", "Zurückholen")).small();
                    let label = tr!("Restore version {version}", "Version {version} zurückholen");
                    if labelled(ui.add_enabled(is_idle, button), &label).clicked() {
                        model.asks_for_restore = Some(backup);
                    }
                });
            });
        }
    });
}

fn card(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui)) {
    ui.add_space(12.0);
    ui.label(style::bold(title).size(12.0).weak());
    Frame::new()
        .fill(style::card(ui.theme()))
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn fact(ui: &mut Ui, name: &str, add_value: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(NAME_COLUMN, ui.spacing().interact_size.y),
            Layout::left_to_right(Align::Min),
            |ui| {
                ui.set_width(NAME_COLUMN);
                ui.weak(name);
            },
        );
        ui.with_layout(Layout::left_to_right(Align::Min), add_value);
    });
}

//! Draws the model and collects what the user wants to do.

use std::path::Path;
use std::time::Duration;

use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Button, CentralPanel, Checkbox, Color32, FontSelection, Frame, Id, Image, Key,
    Label, Layout, Margin, Modal, Panel, ProgressBar, Rect, Response, RichText, ScrollArea, Sense,
    TextEdit, Theme as WindowTheme, Ui, UiBuilder, pos2, vec2,
};
use yaumm_core::check::{CheckEntry, SourceKind, UpdateStatus};
use yaumm_core::custom::{CustomSource, is_built_in};
use yaumm_core::i18n::Language;
use yaumm_core::settings::Theme;
use yaumm_core::tr;

use super::apps::Apps;
use super::model::{
    Action, Activity, GROUPS, Item, ItemState, Mode, Model, Page, opens_other_program,
};
use super::{details, style, symbols};

const SIDEBAR_WIDTH: f32 = 200.0;
const DETAILS_WIDTH: f32 = 330.0;
/// Clicks up here belong to the title bar of macOS.
const TITLE_BAR_HEIGHT: i8 = 30;
const ENTRY_HEIGHT: f32 = 28.0;
const ROW_HEIGHT: f32 = 50.0;
const ROW_MARGIN: f32 = 8.0;
const ICON_SIZE: f32 = 32.0;
const CHECKBOX_WIDTH: f32 = 26.0;
const DIALOG_WIDTH: f32 = 400.0;
const DIALOG_MARGIN: f32 = 20.0;
const MEBIBYTE: u64 = 1024 * 1024;
const MINUTE: Duration = Duration::from_secs(60);

pub fn show(ui: &mut Ui, model: &mut Model, apps: &mut Apps) -> Vec<Action> {
    let mut actions = Vec::new();
    let theme = ui.theme();
    let margin = |left, right, bottom| Margin {
        left,
        right,
        top: TITLE_BAR_HEIGHT,
        bottom,
    };
    let sidebar = Frame::new()
        .fill(style::sidebar(theme))
        .inner_margin(margin(10, 10, 10));
    Panel::left("navigation")
        .exact_size(SIDEBAR_WIDTH)
        .resizable(false)
        .frame(sidebar)
        .show(ui, |ui| navigation(ui, model, apps));
    let content = Frame::new().fill(ui.visuals().panel_fill);
    if matches!(model.page, Page::Updates | Page::Software) && model.chosen_item().is_some() {
        Panel::right("details")
            .exact_size(DETAILS_WIDTH)
            .resizable(false)
            .frame(content.inner_margin(margin(16, 12, 0)))
            .show(ui, |ui| details::show(ui, model, apps, &mut actions));
    }
    if model.page == Page::Updates {
        Panel::bottom("actions")
            .frame(content.inner_margin(Margin::symmetric(18, 2)))
            .show(ui, |ui| action_bar(ui, model, &mut actions));
    }
    CentralPanel::default()
        .frame(content.inner_margin(margin(18, 12, 0)))
        .show(ui, |ui| {
            if let Some(notice) = model.notice.clone() {
                notice_bar(ui, model, &notice);
            }
            match model.page {
                Page::Updates | Page::Software => software(ui, model, apps, &mut actions),
                Page::Backups => backups(ui, model, apps, &mut actions),
                Page::Settings => settings(ui, model, &mut actions),
                Page::Log => log(ui, model),
            }
        });
    dialogs(ui, model, &mut actions);
    actions
}

fn navigation(ui: &mut Ui, model: &mut Model, apps: &Apps) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if let Some(icon) = apps.own_icon() {
            ui.add(Image::from_texture(icon).fit_to_exact_size(vec2(28.0, 28.0)));
        }
        ui.label(style::bold("YaUMM").size(16.0));
    });
    ui.add_space(12.0);
    let count = |count: usize| (count > 0).then_some(count);
    for (page, title, count) in [
        (
            Page::Updates,
            "Updates".to_owned(),
            count(model.outdated_count()),
        ),
        (
            Page::Software,
            tr!("All software", "Alle Programme"),
            count(model.items.len()),
        ),
        (
            Page::Backups,
            "Backups".to_owned(),
            count(model.backups.len()),
        ),
        (Page::Log, tr!("Log", "Protokoll"), None),
        (Page::Settings, tr!("Settings", "Einstellungen"), None),
    ] {
        let is_current = model.page == page && (page != Page::Software || model.filter.is_none());
        let clicked = navigation_entry(ui, &title, count, is_current, |ui, center, color| {
            let color = color.unwrap_or_else(|| style::link(ui.theme()));
            symbols::paint(ui.painter(), center, page, color);
        });
        if clicked {
            model.show(page, None);
        }
    }
    let groups = model.groups();
    if groups.is_empty() {
        return;
    }
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(style::bold(tr!("Sources", "Quellen")).size(11.5).weak());
    });
    ui.add_space(2.0);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (source, count) in groups {
            let is_current = model.page == Page::Software && model.filter == Some(source);
            let title = group_title(source);
            let clicked = navigation_entry(ui, &title, Some(count), is_current, |ui, center, _| {
                ui.painter()
                    .circle_filled(center, 4.0, style::source(source));
            });
            if clicked {
                model.show(Page::Software, Some(source));
            }
        }
    });
}

/// `paint_symbol` gets the colour of the text if the entry is the current one.
fn navigation_entry(
    ui: &mut Ui,
    title: &str,
    count: Option<usize>,
    is_current: bool,
    paint_symbol: impl FnOnce(&Ui, egui::Pos2, Option<Color32>),
) -> bool {
    let size = vec2(ui.available_width(), ENTRY_HEIGHT);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    let label = count.map_or_else(|| title.to_owned(), |count| format!("{title} ({count})"));
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, is_current, label.clone())
    });
    let visuals = ui.visuals();
    let (fill, text, weak) = if is_current {
        let white = Color32::WHITE;
        (style::accent(ui.theme()), white, white)
    } else if response.hovered() || response.has_focus() {
        let fill = style::separator(ui.theme());
        (fill, visuals.text_color(), visuals.weak_text_color())
    } else {
        let fill = Color32::TRANSPARENT;
        (fill, visuals.text_color(), visuals.weak_text_color())
    };
    ui.painter().rect_filled(area, 7.0, fill);
    let symbol = pos2(area.left() + 9.0 + symbols::SIZE / 2.0, area.center().y);
    paint_symbol(ui, symbol, is_current.then_some(text));

    let paint_text = |ui: &Ui, text: &str, size: f32, color: Color32, left: Option<f32>| {
        let font = egui::FontId::proportional(size);
        let right = area.right() - 9.0;
        let width = left.map_or(f32::INFINITY, |left| right - left - 30.0);
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let galley = ui.painter().layout_job(job);
        let x = left.unwrap_or(right - galley.size().x);
        let position = pos2(x, area.center().y - galley.size().y / 2.0);
        ui.painter().galley(position, galley, color);
    };
    paint_text(ui, title, 13.5, text, Some(area.left() + 34.0));
    if let Some(count) = count {
        paint_text(ui, &count.to_string(), 11.5, weak, None);
    }
    response.clicked()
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

/// `subtitle` stands below the title in small letters.
fn title_row(ui: &mut Ui, title: &str, subtitle: &str, add_controls: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(style::bold(title).size(19.0));
            if !subtitle.is_empty() {
                ui.label(RichText::new(subtitle).small().weak());
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), add_controls);
    });
    ui.add_space(10.0);
}

fn software(ui: &mut Ui, model: &mut Model, apps: &mut Apps, actions: &mut Vec<Action>) {
    let title = match (model.page, model.filter) {
        (Page::Updates, _) => "Updates".to_owned(),
        (_, Some(source)) => group_title(source),
        _ => tr!("All software", "Alle Programme"),
    };
    title_row(ui, &title, &last_check(ui, model), |ui| {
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
            .desired_width(170.0);
        let search = ui.add(search);
        if std::mem::take(&mut model.wants_search_focus) {
            search.request_focus();
        }
        if model.activity == Activity::Checking {
            ui.spinner();
        }
    });
    let groups: Vec<(SourceKind, Vec<usize>)> = GROUPS
        .iter()
        .map(|group| (*group, model.visible(*group)))
        .filter(|(_, items)| !items.is_empty())
        .collect();
    if groups.is_empty() {
        empty_state(ui, model);
        return;
    }
    let mut shown = Vec::new();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (source, items) in groups {
            group(ui, model, apps, source, &items, &mut shown, actions);
        }
        ui.add_space(12.0);
    });
    choose_by_key(ui, model, &shown);
}

fn last_check(ui: &Ui, model: &Model) -> String {
    if model.activity == Activity::Checking {
        return tr!(
            "Checking installed software …",
            "Installierte Programme werden geprüft …"
        );
    }
    let Some(time) = model.checked_at else {
        return String::new();
    };
    ui.request_repaint_after(MINUTE);
    match time.elapsed().as_secs() / MINUTE.as_secs() {
        0 => tr!("Checked just now", "Gerade eben geprüft"),
        1 => tr!("Checked a minute ago", "Vor einer Minute geprüft"),
        minutes @ 2..60 => tr!(
            "Checked {minutes} minutes ago",
            "Vor {minutes} Minuten geprüft"
        ),
        60..120 => tr!("Checked an hour ago", "Vor einer Stunde geprüft"),
        minutes => {
            let hours = minutes / 60;
            tr!("Checked {hours} hours ago", "Vor {hours} Stunden geprüft")
        }
    }
}

/// The arrow keys walk through the list, unless they are needed elsewhere.
fn choose_by_key(ui: &Ui, model: &mut Model, shown: &[usize]) {
    let is_dialog_open = model.source_editor.is_some()
        || model.quit_question.is_some()
        || model.installation_question.is_some()
        || model.asks_for_restore.is_some();
    if is_dialog_open || ui.egui_wants_keyboard_input() {
        return;
    }
    for (key, is_forward) in [(Key::ArrowDown, true), (Key::ArrowUp, false)] {
        if ui.input(|input| input.key_pressed(key)) {
            model.move_choice(shown, is_forward);
        }
    }
}

fn empty_state(ui: &mut Ui, model: &Model) {
    let text = if model.activity == Activity::Checking {
        return;
    } else if !model.search.trim().is_empty() {
        tr!(
            "No software matches the search.",
            "Kein Programm passt zur Suche."
        )
    } else if model.checked_at.is_some() {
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
    apps: &mut Apps,
    source: SourceKind,
    items: &[usize],
    shown: &mut Vec<usize>,
    actions: &mut Vec<Action>,
) {
    // Command line tools are numerous and rarely looked at one by one.
    let is_open = source != SourceKind::HomebrewFormula
        || model.filter == Some(source)
        || !model.search.trim().is_empty();
    let id = Id::unique(("group", source, model.page == Page::Updates, model.filter));
    ui.add_space(6.0);
    CollapsingState::load_with_default_open(ui.ctx(), id, is_open)
        .show_header(ui, |ui| {
            source_dot(ui, source);
            ui.label(style::bold(group_title(source)));
            ui.label(RichText::new(items.len().to_string()).weak());
            // Also tells what is selected in a closed group.
            let is_selected = |index: &&usize| {
                let item = &model.items[**index];
                item.is_selected && item.is_outdated()
            };
            let selected = items.iter().filter(is_selected).count();
            if model.page != Page::Updates {
                return;
            }
            if selected > 0 {
                let text = tr!("{selected} selected", "{selected} ausgewählt");
                ui.label(RichText::new(text).small().weak());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(ROW_MARGIN);
                if !opens_other_program(source) {
                    selection_buttons(ui, model, source, items);
                }
            });
        })
        .body_unindented(|ui| {
            for index in items {
                shown.push(*index);
                row(ui, model, apps, *index, actions);
            }
        });
    ui.add_space(8.0);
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

pub fn group_title(source: SourceKind) -> String {
    match source {
        SourceKind::Catalog => "Apps".to_owned(),
        SourceKind::HomebrewFormula => tr!("Homebrew tools", "Homebrew-Werkzeuge"),
        other => other.to_string(),
    }
}

/// The background of a row reacts to clicks, the controls lie on top of it.
fn row(ui: &mut Ui, model: &mut Model, apps: &mut Apps, index: usize, actions: &mut Vec<Action>) {
    let is_idle = model.is_idle();
    let is_chosen = model.is_chosen(&model.items[index]);
    let has_checkbox = model.page == Page::Updates;
    let theme = ui.theme();
    let (area, response) = background(ui, is_chosen);
    let item = &mut model.items[index];
    let name = item.entry.name.clone();
    response.widget_info(|| {
        let label = tr!("{name}: Show details", "{name}: Details zeigen");
        egui::WidgetInfo::selected(egui::Role::Button, true, is_chosen, label)
    });
    if is_chosen && std::mem::take(&mut model.wants_scroll_to_chosen) {
        response.scroll_to_me(None);
    }
    let mut wants_update = false;
    let inner = area.shrink2(vec2(ROW_MARGIN, 0.0));
    let builder = UiBuilder::new()
        .max_rect(inner)
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(builder, |ui| {
        // Otherwise the text would swallow the clicks.
        ui.style_mut().interaction.selectable_labels = false;
        if has_checkbox {
            let place = Rect::from_min_size(inner.min, vec2(CHECKBOX_WIDTH, ROW_HEIGHT));
            ui.allocate_rect(place, Sense::hover());
            if item.is_outdated() && !opens_other_program(item.entry.source) {
                let builder = UiBuilder::new()
                    .max_rect(place)
                    .layout(Layout::left_to_right(Align::Center));
                let mut ui = ui.new_child(builder);
                let checkbox = Checkbox::without_text(&mut item.is_selected);
                let is_selected = checkbox_label(&name);
                labelled(ui.add_enabled(is_idle, checkbox), &is_selected);
            }
        }
        icon(ui, apps, &item.entry, ICON_SIZE);
        ui.add_space(2.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            wants_update = controls(ui, item, is_idle);
            two_lines(ui, |ui| {
                ui.add(Label::new(style::bold(&name)).truncate());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(Label::new(versions(ui, item, 12.0)).truncate());
                    let (text, colour) = state_text(theme, item);
                    if !text.is_empty() {
                        let colour = colour.unwrap_or_else(|| ui.visuals().weak_text_color());
                        let text = RichText::new(text).size(12.0).color(colour);
                        ui.add(Label::new(text).truncate());
                    }
                });
            });
        });
    });
    let entry = item.entry.clone();
    if wants_update {
        model.ask_for_update(&entry, actions);
    } else if response.clicked() {
        model.chosen = Some(entry);
    }
}

fn checkbox_label(name: &str) -> String {
    tr!("{name}: Select", "{name}: Auswählen")
}

fn background(ui: &mut Ui, is_chosen: bool) -> (Rect, Response) {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (area, response) = ui.allocate_exact_size(size, Sense::click());
    let theme = ui.theme();
    if is_chosen {
        ui.painter().rect_filled(area, 8.0, style::chosen(theme));
    } else if response.contains_pointer() || response.has_focus() {
        ui.painter().rect_filled(area, 8.0, style::hovered(theme));
    } else {
        let line = egui::Stroke::new(1.0, style::separator(theme));
        let range = area.left() + ROW_MARGIN..=area.right() - ROW_MARGIN;
        ui.painter().hline(range, area.bottom(), line);
    }
    (area, response)
}

/// Centres a title and the small text below it in the remaining space.
fn two_lines(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let area = ui.available_rect_before_wrap();
    let area = Rect::from_center_size(area.center(), vec2(area.width(), 36.0));
    let builder = UiBuilder::new()
        .max_rect(area)
        .layout(Layout::top_down(Align::Min));
    ui.scope_builder(builder, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.spacing_mut().interact_size.y = 0.0;
        add_contents(ui);
    });
}

/// Progress or a button. Returns whether the user wants to update.
fn controls(ui: &mut Ui, item: &Item, is_idle: bool) -> bool {
    match &item.state {
        ItemState::Waiting => {
            ui.weak(tr!("Waiting", "Wartet"));
        }
        ItemState::Running(None) => {
            ui.weak(tr!("In progress …", "Läuft …"));
            ui.spinner();
        }
        ItemState::Running(Some(progress)) => match progress.total {
            // Loading is done; what follows has no measurable progress.
            Some(total) if progress.received >= total => {
                ui.weak(tr!("Installing …", "Wird installiert …"));
                ui.spinner();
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
                ui.add(ProgressBar::new(share).text(text).desired_width(150.0));
            }
            None => {
                ui.weak(tr!(
                    "{} MB loaded",
                    "{} MB geladen",
                    progress.received / MEBIBYTE
                ));
                ui.spinner();
            }
        },
        _ if !item.is_outdated() => {}
        _ => {
            let title = if opens_other_program(item.entry.source) {
                tr!("Open {}", "{} öffnen", group_title(item.entry.source))
            } else {
                tr!("Update", "Aktualisieren")
            };
            let response = ui.add_enabled(is_idle, Button::new(&title));
            let label = format!("{}: {title}", item.entry.name);
            return labelled(response, &label).clicked();
        }
    }
    false
}

/// Tells screen readers what a control is about.
pub fn labelled(response: Response, label: &str) -> Response {
    let is_enabled = response.enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, is_enabled, label));
    response
}

pub fn primary_button(ui: &Ui, title: &str) -> Button<'static> {
    Button::new(RichText::new(title).color(Color32::WHITE)).fill(style::accent(ui.theme()))
}

pub fn source_dot(ui: &mut Ui, source: SourceKind) {
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let (area, _) = ui.allocate_exact_size(vec2(10.0, height), Sense::hover());
    ui.painter()
        .circle_filled(area.center(), 4.0, style::source(source));
}

pub fn icon(ui: &mut Ui, apps: &mut Apps, entry: &CheckEntry, size: f32) {
    icon_of(ui, apps, entry.path.as_deref(), entry.source, size);
}

fn icon_of(ui: &mut Ui, apps: &mut Apps, app: Option<&Path>, source: SourceKind, size: f32) {
    let (area, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    // Icons are only loaded for what the user gets to see.
    if !ui.is_rect_visible(area) {
        return;
    }
    match app.and_then(|app| apps.icon(app)) {
        Some(icon) => Image::from_texture(&icon).paint_at(ui, area),
        None => symbols::paint_placeholder(ui.painter(), area, style::source(source)),
    }
}

/// The installed version and, in case of an update, the new one.
pub fn versions(ui: &Ui, item: &Item, size: f32) -> LayoutJob {
    let installed = item.entry.installed.as_deref().unwrap_or("–");
    let mut job = LayoutJob::default();
    let mut append = |text: RichText| {
        text.size(size)
            .append_to(&mut job, ui.style(), FontSelection::Default, Align::Center);
    };
    append(RichText::new(installed).weak());
    if let UpdateStatus::Outdated { latest, .. } = &item.entry.status {
        append(RichText::new("  →  ").weak());
        append(style::bold(latest).color(style::link(ui.theme())));
    }
    job
}

/// What is worth saying besides the versions. Without a colour it is a matter
/// of course.
pub fn state_text(theme: WindowTheme, item: &Item) -> (String, Option<Color32>) {
    match (&item.state, &item.entry.status) {
        (ItemState::Done(text), _) => (text.clone(), Some(style::success(theme))),
        (ItemState::Failed(text), _) => (text.clone(), Some(style::error(theme))),
        (_, UpdateStatus::Outdated { major: true, .. }) => (
            tr!("New major version", "Neue Hauptversion"),
            Some(style::warning(theme)),
        ),
        (_, UpdateStatus::Outdated { .. }) => (String::new(), None),
        (_, UpdateStatus::UpToDate) => (tr!("Up to date", "Aktuell"), None),
        (_, UpdateStatus::Discontinued) => (
            tr!("No longer offered", "Wird nicht mehr angeboten"),
            Some(style::warning(theme)),
        ),
        (_, UpdateStatus::Unknown { reason }) => (reason.to_string(), None),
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
            let install = primary_button(ui, &tr!("Install", "Installieren"));
            if ui.add_enabled(can_start, install).clicked() {
                model.installation_question = Some(selected_entries(model, |_| true));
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

fn backups(ui: &mut Ui, model: &mut Model, apps: &mut Apps, actions: &mut Vec<Action>) {
    title_row(ui, "Backups", "", |ui| {
        if ui
            .button(tr!("Show in Finder", "Im Finder zeigen"))
            .clicked()
        {
            actions.push(Action::Open(model.backup_folder.clone()));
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
        ui.spacing_mut().item_spacing.y = 0.0;
        for backup in model.backups.clone() {
            let size = vec2(ui.available_width(), ROW_HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                ui.set_min_size(size);
                ui.add_space(ROW_MARGIN);
                let version = backup.version().unwrap_or("–").to_owned();
                let button = Button::new(tr!("Restore", "Zurückholen"));
                let label = tr!(
                    "{} {version}: Restore",
                    "{} {version}: Zurückholen",
                    backup.name()
                );
                if labelled(ui.add_enabled(is_idle, button), &label).clicked() {
                    model.asks_for_restore = Some(backup.clone());
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space(ROW_MARGIN);
                    // The backup itself is not recognizable as an app.
                    let app = Some(backup.original_path());
                    icon_of(ui, apps, app, SourceKind::Catalog, ICON_SIZE);
                    ui.add_space(2.0);
                    two_lines(ui, |ui| {
                        ui.add(Label::new(style::bold(backup.name())).truncate());
                        ui.add(Label::new(RichText::new(version).size(12.0).weak()).truncate());
                    });
                });
            });
        }
    });
}

fn settings(ui: &mut Ui, model: &Model, actions: &mut Vec<Action>) {
    title_row(ui, &tr!("Settings", "Einstellungen"), "", |_| {});
    ui.label(style::bold(tr!(
        "Folder for downloads",
        "Ordner für Downloads"
    )));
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
            actions.push(Action::Open(model.download_folder.clone()));
        }
    });
    ui.add_space(20.0);
    ui.label(style::bold(tr!("Language", "Sprache")));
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
    ui.label(style::bold(tr!("Appearance", "Erscheinungsbild")));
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
    ui.label(style::bold(tr!("GOG account", "GOG-Konto")));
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
    title_row(ui, &tr!("Log", "Protokoll"), "", |ui| {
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

/// Stays open while the source is being tried out.
fn source_dialog(ui: &Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let is_idle = model.is_idle();
    let Some(editor) = &mut model.source_editor else {
        return;
    };
    let mut is_closed = false;
    let frame = Frame::popup(ui.style()).inner_margin(DIALOG_MARGIN);
    Modal::new(Id::unique("source"))
        .frame(frame)
        .show(ui.ctx(), |ui| {
            ui.set_width(DIALOG_WIDTH);
            let title = tr!("Source of {}", "Quelle von {}", editor.entry.name);
            ui.label(style::bold(title).size(16.0));
            ui.add_space(6.0);
            ui.label(tr!(
                "Enter a GitHub project or the address of a Sparkle feed. YaUMM then looks \
                 for updates of this app only there. Choose a source that you trust.",
                "Gib ein GitHub-Projekt oder die Adresse eines Sparkle-Feeds ein. YaUMM sucht \
                 Updates dieser App dann nur noch dort. Nimm eine Quelle, der du vertraust."
            ));
            ui.add_space(8.0);
            let hint = tr!(
                "owner/project or https://…/appcast.xml",
                "besitzer/projekt oder https://…/appcast.xml"
            );
            let field = TextEdit::singleline(&mut editor.text)
                .hint_text(hint)
                .desired_width(f32::INFINITY);
            let field = ui.add_enabled(is_idle, field);
            if std::mem::take(&mut editor.wants_focus) {
                field.request_focus();
            }
            if field.changed() {
                editor.error = None;
            }
            if let Some(error) = &editor.error {
                ui.label(RichText::new(error).color(style::error(ui.theme())));
            }
            ui.add_space(14.0);
            let is_confirmed =
                field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let save = primary_button(ui, &tr!("Save", "Sichern"));
                let can_save = is_idle && !editor.text.trim().is_empty();
                if ui.add_enabled(can_save, save).clicked() || (can_save && is_confirmed) {
                    match editor.text.parse::<CustomSource>() {
                        Ok(source) => {
                            editor.error = None;
                            actions.push(Action::SetSource(editor.entry.clone(), Some(source)));
                        }
                        Err(error) => editor.error = Some(error.to_string()),
                    }
                }
                let cancel = Button::new(tr!("Cancel", "Abbrechen"));
                is_closed = ui.add_enabled(is_idle, cancel).clicked()
                    || (is_idle && ui.input(|input| input.key_pressed(Key::Escape)));
                if !is_idle {
                    ui.spinner();
                }
                let is_removable = editor.entry.source == SourceKind::Custom
                    && !is_built_in(editor.entry.package.as_deref());
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let remove = Button::new(tr!("Remove source", "Quelle entfernen"));
                    if is_removable && ui.add_enabled(is_idle, remove).clicked() {
                        actions.push(Action::SetSource(editor.entry.clone(), None));
                    }
                });
            });
        });
    if is_closed {
        model.source_editor = None;
    }
}

fn dialogs(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    source_dialog(ui, model, actions);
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
    if let Some(entries) = model.installation_question.clone() {
        let is_major = |entry: &&CheckEntry| {
            matches!(entry.status, UpdateStatus::Outdated { major: true, .. })
        };
        let major = entries.iter().filter(is_major).count();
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
                model.installation_question = None;
                actions.push(Action::Process(Mode::Install, entries));
            }
            Some(false) => model.installation_question = None,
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
            ui.label(style::bold(title).size(16.0));
            ui.add_space(6.0);
            ui.label(text);
            ui.add_space(14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(primary_button(ui, yes)).clicked() {
                    answer = Some(true);
                }
                if ui.button(no).clicked() || ui.input(|input| input.key_pressed(Key::Escape)) {
                    answer = Some(false);
                }
            });
        });
    answer
}

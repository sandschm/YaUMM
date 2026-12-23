//! Operates the window like a user.

use std::path::{Path, PathBuf};

use eframe::egui::{Theme, Ui};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use yaumm_core::check::{CheckEntry, Reason, Report, SourceKind, UpdateStatus};
use yaumm_core::download::Progress;
use yaumm_core::i18n::{self, Language};
use yaumm_core::settings;

use super::model::tests::{all_tools, checked_model, entry, outdated};
use super::model::{Action, Activity, Event, Mode, Model, Page};
use super::{style, view};
use crate::tools::Tools;

struct Scene {
    model: Model,
    actions: Vec<Action>,
}

fn window(model: Model, theme: Theme) -> Harness<'static, Scene> {
    let scene = Scene {
        model,
        actions: Vec::new(),
    };
    let mut is_styled = false;
    let mut harness = Harness::builder()
        .with_size([980.0, 700.0])
        .with_theme(theme)
        .build_ui_state(
            move |ui: &mut Ui, scene: &mut Scene| {
                if !is_styled {
                    style::apply(ui.ctx());
                    is_styled = true;
                }
                scene.actions.extend(view::show(ui, &mut scene.model));
            },
            scene,
        );
    harness.run_steps(4);
    harness
}

fn click(harness: &mut Harness<'_, Scene>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_steps(4);
}

fn names(entries: &[CheckEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.name.as_str()).collect()
}

#[test]
fn installation_starts_only_after_confirmation() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Install");
    assert!(harness.state().actions.is_empty());
    click(&mut harness, "Cancel");
    assert!(harness.state().actions.is_empty());
    click(&mut harness, "Install");
    click(&mut harness, "Install now");
    let [Action::Process(Mode::Install, entries)] = harness.state().actions.as_slice() else {
        panic!("unexpected: {:?}", harness.state().actions);
    };
    assert_eq!(names(entries), ["Keka", "gh"]);
}

#[test]
fn major_upgrade_is_mentioned_when_it_is_chosen() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Little Snitch");
    click(&mut harness, "Install");
    let hint = harness.query_by_label_contains("new major versions (1)");
    assert!(hint.is_some());
}

#[test]
fn downloads_leave_out_what_has_no_file() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Download only");
    let [Action::Process(Mode::Download, entries)] = harness.state().actions.as_slice() else {
        panic!("unexpected: {:?}", harness.state().actions);
    };
    assert_eq!(names(entries), ["Keka"]);
}

#[test]
fn whole_groups_can_be_selected() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Apps: Select All");
    assert_eq!(harness.state().model.selected().count(), 3);
    click(&mut harness, "Apps: Select None");
    assert_eq!(harness.state().model.selected().count(), 1);
}

#[test]
fn a_single_app_is_quickly_chosen() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Clear selection");
    assert_eq!(harness.state().model.selected().count(), 0);
    click(&mut harness, "Keka");
    click(&mut harness, "Install");
    assert!(harness.query_by_label("Update Keka?").is_some());
}

#[test]
fn nothing_can_be_started_twice() {
    let mut model = checked_model();
    model.activity = Activity::Checking;
    let mut harness = window(model, Theme::Light);
    click(&mut harness, "Install");
    click(&mut harness, "Check again");
    assert!(harness.state().actions.is_empty());
    assert!(!harness.state().model.asks_for_installation);
}

#[test]
fn question_about_running_apps_is_answered() {
    for (button, expected) in [("Quit", true), ("Skip", false)] {
        let mut model = checked_model();
        model.apply(Event::QuitQuestion("Docker".to_owned()));
        let mut harness = window(model, Theme::Light);
        click(&mut harness, button);
        let actions = &harness.state().actions;
        assert_eq!(actions.first(), Some(&Action::AnswerQuit(expected)));
    }
}

#[test]
fn tools_that_are_not_installed_are_not_mentioned() {
    let mut model = checked_model();
    model.tools = Tools::default();
    model
        .items
        .retain(|item| item.entry.source == SourceKind::Catalog);
    for (page, asks_for_installation) in [
        (Page::Updates, true),
        (Page::Backups, false),
        (Page::Settings, false),
    ] {
        model.page = page;
        model.asks_for_installation = asks_for_installation;
        let harness = window(std::mem::take(&mut model), Theme::Light);
        for name in ["Homebrew", "SDKMAN", "GOG"] {
            assert!(
                harness.query_all_by_label_contains(name).next().is_none(),
                "{name}"
            );
        }
        model = checked_model();
        model.tools = Tools::default();
        model
            .items
            .retain(|item| item.entry.source == SourceKind::Catalog);
    }
}

#[test]
fn gog_account_appears_for_those_who_have_games() {
    let mut model = realistic_model();
    model.page = Page::Settings;
    let harness = window(model, Theme::Light);
    assert!(harness.query_by_label("GOG account").is_some());
}

#[test]
fn window_speaks_german() {
    i18n::override_on_this_thread(Some(Language::German));
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Installieren");
    let question = harness.query_by_label("2 Updates installieren?").is_some();
    click(&mut harness, "Abbrechen");
    let reasons = |harness: &mut Harness<'_, Scene>| {
        harness.state_mut().model.page = Page::Software;
        harness.run_steps(4);
        harness
            .query_by_label("Keine Update-Quelle bekannt")
            .is_some()
    };
    let german = reasons(&mut harness);
    i18n::override_on_this_thread(None);
    assert!(question && german);
    // Texts of an earlier check follow the language as well.
    harness.run_steps(2);
    assert!(harness.query_by_label("No update source known").is_some());
}

#[test]
fn language_and_theme_can_be_chosen() {
    let mut model = checked_model();
    model.page = Page::Settings;
    let mut harness = window(model, Theme::Light);
    for label in ["Deutsch", "Dark", "System (English)", "System"] {
        click(&mut harness, label);
    }
    // The defaults are chosen already, so clicking them changes nothing.
    assert_eq!(
        harness.state().actions,
        [
            Action::SetLanguage(Some(Language::German)),
            Action::SetTheme(settings::Theme::Dark)
        ]
    );
}

/// Renders pictures for a look at the design:
/// `YAUMM_SCREENSHOTS=<folder> cargo test -- --ignored screenshots`
#[test]
#[ignore = "only needed to look at the design"]
fn screenshots() {
    let folder = PathBuf::from(std::env::var("YAUMM_SCREENSHOTS").unwrap());
    let save = |name: &str, model: Model, theme: Theme| {
        let image = window(model, theme).render().unwrap();
        image.save(folder.join(name)).unwrap();
    };
    save("updates.png", busy_model(), Theme::Light);
    save("updates-dark.png", realistic_model(), Theme::Dark);
    let mut model = realistic_model();
    model.page = Page::Software;
    save("software.png", model, Theme::Light);
    let mut model = realistic_model();
    model.asks_for_installation = true;
    model.items[3].is_selected = true;
    save("dialog.png", model, Theme::Light);
    let mut model = realistic_model();
    model.page = Page::Settings;
    model.download_folder = Path::new("/Users/example/Downloads/YaUMM").to_owned();
    save("settings.png", model, Theme::Light);
}

fn realistic_model() -> Model {
    let app = |name, latest, major| entry(name, SourceKind::Catalog, outdated(latest, major));
    let mut entries = vec![
        app("Backdrop", "3.1", true),
        app("BambuStudio", "02.09.02.65", false),
        app("HandBrake", "1.12.0", false),
        app("Little Snitch", "7.0", true),
        app("Proton Pass", "1.46.0", false),
        app("VLC", "3.0.24", false),
        entry("Docker", SourceKind::Catalog, UpdateStatus::UpToDate),
        entry("OpenEmu", SourceKind::Catalog, UpdateStatus::Discontinued),
        entry(
            "Warp",
            SourceKind::Homebrew,
            outdated("0.2026.12.16.08.18.stable_00", false),
        ),
        entry(
            "IntelliJ IDEA",
            SourceKind::JetBrainsToolbox,
            outdated("2026.3.2", false),
        ),
        entry("TestFlight", SourceKind::AppStore, outdated("4.4.1", false)),
        entry(
            "java 21 (amzn)",
            SourceKind::Sdkman,
            outdated("21.0.13.1.2-amzn", false),
        ),
        entry(
            "Indiana Jones® and the Last Crusade™ with a long name",
            SourceKind::Gog,
            UpdateStatus::UpToDate,
        ),
        entry(
            "eM Client",
            SourceKind::None,
            UpdateStatus::unknown(Reason::NoSource),
        ),
    ];
    entries.extend(["gh", "node", "wget"].map(|name| {
        entry(
            name,
            SourceKind::HomebrewFormula,
            outdated("2.108.0", false),
        )
    }));
    let mut model = Model::default();
    let report = Report {
        entries,
        warnings: Vec::new(),
    };
    model.apply(Event::Checked(report, all_tools()));
    model
}

fn busy_model() -> Model {
    let mut model = realistic_model();
    let entries: Vec<CheckEntry> = model.selected().map(|item| item.entry.clone()).collect();
    model.start(&entries);
    let done = yaumm_core::install::InstallOutcome::Installed { backup: None };
    let success = super::model::Success::Installed(done);
    model.apply(Event::Finished(entries[0].clone(), Ok(success)));
    let error = "Proton Pass is still running".to_owned();
    model.apply(Event::Finished(entries[2].clone(), Err(error)));
    let progress = Progress {
        received: 31 << 20,
        total: Some(49 << 20),
    };
    model.apply(Event::Progress(entries[1].clone(), progress));
    model
}

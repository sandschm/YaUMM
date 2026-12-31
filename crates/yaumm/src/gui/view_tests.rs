//! Operates the window like a user.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use eframe::egui::{Key, Theme, Ui};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use yaumm_core::check::{CheckEntry, Reason, Report, SourceKind, UpdateStatus};
use yaumm_core::download::Progress;
use yaumm_core::i18n::{self, Language};
use yaumm_core::releases::{Block, ReleaseNotes};
use yaumm_core::settings;
use yaumm_core::sources::Description;

use super::apps::Apps;
use super::model::tests::{all_tools, checked_model, entry, outdated};
use super::model::{Action, Activity, Event, Mode, Model, Notes, Page, SourceEditor};
use super::{style, view};
use crate::tools::Tools;

struct Scene {
    model: Model,
    apps: Option<Apps>,
    actions: Vec<Action>,
}

fn window(model: Model, theme: Theme) -> Harness<'static, Scene> {
    let scene = Scene {
        model,
        apps: None,
        actions: Vec::new(),
    };
    let mut harness = Harness::builder()
        .with_size([1120.0, 720.0])
        .with_theme(theme)
        .build_ui_state(
            move |ui: &mut Ui, scene: &mut Scene| {
                let apps = scene.apps.get_or_insert_with(|| {
                    style::apply(ui.ctx());
                    Apps::new(ui.ctx())
                });
                scene.actions.extend(view::show(ui, &mut scene.model, apps));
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
    click(&mut harness, "Little Snitch: Select");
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
    click(&mut harness, "Keka: Select");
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
    assert!(harness.state().model.installation_question.is_none());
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
    for (page, is_question_open) in [
        (Page::Updates, true),
        (Page::Backups, false),
        (Page::Settings, false),
    ] {
        model.page = page;
        model.installation_question = is_question_open.then(|| vec![model.items[0].entry.clone()]);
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
fn a_source_is_assigned_after_a_typo() {
    let mut model = realistic_model();
    model.page = Page::Software;
    // Otherwise the app is further down and cannot be clicked.
    model.search = "client".to_owned();
    let mut harness = window(model, Theme::Light);
    click(&mut harness, "eM Client: Show details");
    click(&mut harness, "Change source …");
    let enter = |harness: &mut Harness<'_, Scene>, text: &str| {
        let editor = harness.state_mut().model.source_editor.as_mut().unwrap();
        text.clone_into(&mut editor.text);
        harness.run_steps(4);
        click(harness, "Save");
    };
    enter(&mut harness, "http://x.example/a.xml");
    assert!(harness.state().actions.is_empty());
    assert!(harness.query_by_label_contains("Only addresses").is_some());
    enter(&mut harness, "https://github.com/a/b");
    let [Action::SetSource(entry, Some(source))] = harness.state().actions.as_slice() else {
        panic!("unexpected: {:?}", harness.state().actions);
    };
    assert_eq!(
        (entry.name.as_str(), source.to_string().as_str()),
        ("eM Client", "a/b")
    );

    // The dialog only closes when the source has answered.
    let refused = Event::SourceRefused("Nothing there".to_owned());
    harness.state_mut().model.apply(refused);
    harness.run_steps(4);
    assert!(harness.query_by_label("Nothing there").is_some());
    harness.state_mut().model.apply(Event::SourceSaved);
    harness.run_steps(4);
    assert!(harness.query_by_label("Source of eM Client").is_none());
}

#[test]
fn only_assigned_sources_can_be_removed() {
    for (package, is_removable) in [("a/b", true), ("sandschm/YaUMM", false)] {
        let mut model = checked_model();
        let mut app = entry("Demo", SourceKind::Custom, UpdateStatus::UpToDate);
        app.package = Some(package.to_owned());
        model.source_editor = Some(SourceEditor::new(app.clone()));
        let mut harness = window(model, Theme::Light);
        let button = harness.query_by_label("Remove source").is_some();
        assert_eq!(button, is_removable, "{package}");
        if is_removable {
            click(&mut harness, "Remove source");
            assert_eq!(harness.state().actions, [Action::SetSource(app, None)]);
        }
    }
}

#[test]
fn sources_are_only_offered_where_they_can_be_changed() {
    for (app, is_offered) in [("Vivaldi", true), ("iTerm", false)] {
        let mut model = realistic_model();
        model.page = Page::Software;
        app.clone_into(&mut model.search);
        let mut harness = window(model, Theme::Light);
        click(&mut harness, &format!("{app}: Show details"));
        let button = harness.query_by_label("Change source …");
        assert_eq!(button.is_some(), is_offered, "{app}");
    }
}

#[test]
fn a_single_update_is_started_from_the_list_and_the_details() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Keka: Update");
    click(&mut harness, "Install now");
    click(&mut harness, "Little Snitch: Show details");
    click(&mut harness, "Update");
    let hint = harness.query_by_label_contains("new major versions (1)");
    assert!(hint.is_some());
    click(&mut harness, "Install now");
    let started: Vec<_> = harness
        .state()
        .actions
        .iter()
        .map(|action| match action {
            Action::Process(Mode::Install, entries) => names(entries),
            other => panic!("unexpected: {other:?}"),
        })
        .collect();
    assert_eq!(started, [["Keka"], ["Little Snitch"]]);
    // The selection is meant for the common start and stays as it was.
    assert_eq!(harness.state().model.selected().count(), 2);
}

#[test]
fn other_programs_open_without_a_question() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "Xcode: Open App Store");
    let [Action::Process(Mode::Install, entries)] = harness.state().actions.as_slice() else {
        panic!("unexpected: {:?}", harness.state().actions);
    };
    assert_eq!(names(entries), ["Xcode"]);
}

#[test]
fn details_open_with_a_click_and_close_again() {
    let mut harness = window(realistic_model(), Theme::Light);
    assert!(harness.query_by_label("Close details").is_none());
    click(&mut harness, "Vivaldi: Show details");
    let summary = "Web browser with built-in email client";
    assert!(harness.query_by_label(summary).is_some());
    click(&mut harness, "Website of the publisher");
    click(&mut harness, "Open app");
    click(&mut harness, "Show in Finder");
    let path = PathBuf::from("/Applications/Vivaldi.app");
    assert_eq!(
        harness.state().actions,
        [
            Action::OpenPage("https://vivaldi.com/".to_owned()),
            Action::Open(path.clone()),
            Action::ShowInFinder(path),
        ]
    );
    click(&mut harness, "Close details");
    assert!(harness.query_by_label(summary).is_none());
}

#[test]
fn release_notes_are_shown_in_the_details() {
    let mut model = checked_model();
    let keka = model.items[0].entry.clone();
    model.chosen = Some(keka.clone());
    assert!(model.take_notes_request().is_some());
    let mut harness = window(model, Theme::Light);
    assert!(harness.query_by_label("Loading …").is_some());

    let failed = Notes::Failed("No connection".to_owned());
    harness
        .state_mut()
        .model
        .apply(Event::Noted(keka.clone(), failed));
    harness.run_steps(4);
    assert!(harness.query_by_label("No connection").is_some());
    click(&mut harness, "Try again");
    assert!(harness.state_mut().model.take_notes_request().is_some());

    let point = |number| Block::Point {
        depth: 0,
        text: format!("Change {number}"),
    };
    let page = "https://x.example/notes".to_owned();
    let found = Notes::Found(ReleaseNotes {
        version: "1.6.8".to_owned(),
        blocks: (1..=20).map(point).collect(),
        page: Some(page.clone()),
    });
    harness.state_mut().model.apply(Event::Noted(keka, found));
    harness.run_steps(4);
    assert!(harness.query_by_label("What's new in 1.6.8").is_some());
    assert!(harness.query_by_label("Change 10").is_some());
    assert!(harness.query_by_label("Change 11").is_none());
    click(&mut harness, "Read in the browser");
    assert_eq!(harness.state().actions, [Action::OpenPage(page)]);
    click(&mut harness, "Show more");
    assert!(harness.query_by_label("Change 20").is_some());
}

#[test]
fn arrow_keys_walk_through_the_list_but_not_while_typing() {
    let mut harness = window(checked_model(), Theme::Light);
    let chosen = |harness: &Harness<'_, Scene>| {
        let item = harness.state().model.chosen_item();
        item.map(|item| item.entry.name.clone())
    };
    let press = |harness: &mut Harness<'_, Scene>, key| {
        harness.key_press(key);
        harness.run_steps(4);
    };
    press(&mut harness, Key::ArrowDown);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(chosen(&harness).as_deref(), Some("Little Snitch"));
    press(&mut harness, Key::ArrowUp);
    assert_eq!(chosen(&harness).as_deref(), Some("Keka"));
    harness.state_mut().model.wants_search_focus = true;
    harness.run_steps(4);
    press(&mut harness, Key::ArrowDown);
    assert_eq!(chosen(&harness).as_deref(), Some("Keka"));
}

#[test]
fn sidebar_limits_the_list_to_one_source() {
    let mut harness = window(checked_model(), Theme::Light);
    click(&mut harness, "App Store (1)");
    assert!(harness.query_by_label("Xcode: Show details").is_some());
    assert!(harness.query_by_label("Keka: Show details").is_none());
    click(&mut harness, "Xcode: Show details");
    click(&mut harness, "All software (7)");
    assert!(harness.state().model.chosen.is_none());
    assert!(harness.query_by_label("Keka: Show details").is_some());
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
        let mut harness = window(model, theme);
        // The icons are loaded in the background.
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(50));
            harness.run_steps(1);
        }
        let image = harness.render().unwrap();
        image.save(folder.join(name)).unwrap();
    };
    let with_details = |mut model: Model, index: usize| {
        model.chosen = Some(model.items[index].entry.clone());
        model
    };
    save(
        "updates.png",
        with_details(realistic_model(), 5),
        Theme::Light,
    );
    save(
        "updates-dark.png",
        with_details(busy_model(), 2),
        Theme::Dark,
    );
    save("busy.png", busy_model(), Theme::Light);
    let mut model = realistic_model();
    model.page = Page::Software;
    save("software.png", model, Theme::Light);
    let mut model = realistic_model();
    model.page = Page::Software;
    let mut editor = SourceEditor::new(model.items[13].entry.clone());
    editor.text = "owner/project".to_owned();
    editor.error = Some("No suitable release found there".to_owned());
    model.source_editor = Some(editor);
    save("source.png", model, Theme::Light);
    let mut model = realistic_model();
    model.installation_question = Some(vec![
        model.items[2].entry.clone(),
        model.items[5].entry.clone(),
    ]);
    save("dialog.png", model, Theme::Light);
    let mut model = realistic_model();
    model.page = Page::Settings;
    model.download_folder = Path::new("/Users/example/Downloads/YaUMM").to_owned();
    save("settings.png", model, Theme::Light);
}

fn realistic_model() -> Model {
    let app = |name, latest, major| entry(name, SourceKind::Catalog, outdated(latest, major));
    let mut entries = vec![
        app("BambuStudio", "02.09.02.65", false),
        app("Firefox", "1.12.0", false),
        app("Obsidian", "2.0", true),
        app("Proton Pass", "1.46.0", false),
        app("Thunderbird", "1.3.1", false),
        app("Vivaldi", "8.3.4191.69", false),
        entry("Docker", SourceKind::Catalog, UpdateStatus::UpToDate),
        entry("OpenEmu", SourceKind::Catalog, UpdateStatus::Discontinued),
        entry("iTerm", SourceKind::Homebrew, outdated("1.7.0", false)),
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
    for entry in &mut entries {
        let is_app = !matches!(
            entry.source,
            SourceKind::HomebrewFormula | SourceKind::Sdkman
        );
        if entry.name == "Vivaldi" {
            entry.installed = Some("8.3.4191.64".to_owned());
        }
        entry.path = is_app.then(|| PathBuf::from(format!("/Applications/{}.app", entry.name)));
    }
    let mut model = Model::default();
    model.apply(Event::Described(HashMap::from([(
        "vivaldi".to_owned(),
        Description {
            summary: Some("Web browser with built-in email client".to_owned()),
            homepage: Some("https://vivaldi.com/".to_owned()),
        },
    )])));
    let report = Report {
        entries,
        warnings: Vec::new(),
    };
    model.apply(Event::Checked(report, all_tools()));
    let point = |text: &str| Block::Point {
        depth: 0,
        text: text.to_owned(),
    };
    let notes = ReleaseNotes {
        version: "8.3.4191.69".to_owned(),
        blocks: vec![
            Block::Heading("Minor Update 11".to_owned()),
            point("[Chromium] Update to 156.0.8078.164 ESR"),
            point("[DNT] Support Californian Global Privacy Control specification"),
        ],
        page: Some("https://vivaldi.com/blog/".to_owned()),
    };
    let vivaldi = model.items[5].entry.clone();
    model.apply(Event::Noted(vivaldi, Notes::Found(notes)));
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

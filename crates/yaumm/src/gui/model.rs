//! What the window shows, without any drawing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use yaumm_core::check::{CheckEntry, Report, SourceKind, UpdateStatus};
use yaumm_core::custom::CustomSource;
use yaumm_core::download::Progress;
use yaumm_core::i18n::Language;
use yaumm_core::install::{Backup, InstallOutcome};
use yaumm_core::releases::{ReleaseNotes, has_release_notes};
use yaumm_core::settings::{Settings, Theme};
use yaumm_core::sources::Description;
use yaumm_core::tr;

use crate::tools::Tools;

const MAX_LOG_LINES: usize = 5000;

/// Groups in the order in which they are shown.
pub const GROUPS: [SourceKind; 11] = [
    SourceKind::Catalog,
    SourceKind::Custom,
    SourceKind::Homebrew,
    SourceKind::Microsoft,
    SourceKind::JetBrainsToolbox,
    SourceKind::AppStore,
    SourceKind::Gog,
    SourceKind::Sdkman,
    SourceKind::HomebrewFormula,
    SourceKind::System,
    SourceKind::None,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Updates,
    Software,
    Backups,
    Settings,
    Log,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Download,
    Install,
}

/// What the view asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Check,
    Process(Mode, Vec<CheckEntry>),
    Stop,
    AnswerQuit(bool),
    Restore(Backup),
    ChooseFolder,
    /// `None` follows the system.
    SetLanguage(Option<Language>),
    SetTheme(Theme),
    /// Opens a folder or an app.
    Open(PathBuf),
    ShowInFinder(PathBuf),
    OpenPage(String),
    /// `None` goes back to the source that YaUMM finds itself.
    SetSource(CheckEntry, Option<CustomSource>),
    GogLogin,
    GogStatus,
    GogLogout,
}

/// What the background work reports.
#[derive(Debug)]
pub enum Event {
    /// By the name of the package in the catalog.
    Described(HashMap<String, Description>),
    Checked(Report, Tools),
    Noted(CheckEntry, Notes),
    /// Something else was chosen before the notes were looked up.
    NotesSkipped(CheckEntry),
    CheckFailed(String),
    Started(CheckEntry),
    Progress(CheckEntry, Progress),
    Finished(CheckEntry, Result<Success, String>),
    QuitQuestion(String),
    SourceSaved,
    SourceRefused(String),
    Backups(Vec<Backup>),
    Log(String),
    Notice(String),
    Idle,
}

/// What is known about the changes in a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notes {
    Loading,
    Missing,
    Found(ReleaseNotes),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Success {
    Downloaded,
    Installed(InstallOutcome),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemState {
    Untouched,
    Waiting,
    Running(Option<Progress>),
    Done(String),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub entry: CheckEntry,
    pub is_selected: bool,
    pub state: ItemState,
}

impl Item {
    fn new(entry: CheckEntry) -> Self {
        // Major upgrades may cost money, so choosing them is up to the user.
        let is_selected = !opens_other_program(entry.source)
            && matches!(entry.status, UpdateStatus::Outdated { major: false, .. });
        Self {
            entry,
            is_selected,
            state: ItemState::Untouched,
        }
    }

    pub fn is_outdated(&self) -> bool {
        matches!(self.entry.status, UpdateStatus::Outdated { .. })
    }

    /// Finished items stay visible until the next check.
    fn is_worth_showing(&self) -> bool {
        self.is_outdated() || self.state != ItemState::Untouched
    }
}

/// Versions change with an update and sources by hand, the place does not.
fn is_same_software(one: &CheckEntry, other: &CheckEntry) -> bool {
    match (&one.path, &other.path) {
        (Some(one), Some(other)) => one == other,
        _ => one.source == other.source && one.name == other.name,
    }
}

/// These sources are updated as a whole in their own program.
pub fn opens_other_program(source: SourceKind) -> bool {
    matches!(source, SourceKind::AppStore | SourceKind::JetBrainsToolbox)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Activity {
    #[default]
    Idle,
    Checking,
    /// Updates or a restore are in progress.
    Working {
        done: usize,
        total: usize,
        is_stopping: bool,
    },
}

/// The dialog in which the user assigns a source to an app.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceEditor {
    pub entry: CheckEntry,
    pub text: String,
    pub error: Option<String>,
    pub wants_focus: bool,
}

impl SourceEditor {
    pub fn new(entry: CheckEntry) -> Self {
        let text = match entry.source {
            SourceKind::Custom => entry.package.clone().unwrap_or_default(),
            _ => String::new(),
        };
        Self {
            entry,
            text,
            error: None,
            wants_focus: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct Model {
    pub page: Page,
    pub search: String,
    /// Limits the page with all software to one group.
    pub filter: Option<SourceKind>,
    pub items: Vec<Item>,
    pub descriptions: HashMap<String, Description>,
    /// A new version is a different entry and therefore gets new notes.
    pub notes: Vec<(CheckEntry, Notes)>,
    /// Long notes are only shown as a whole on demand.
    pub unfolded_notes: Option<CheckEntry>,
    /// What the details are shown of.
    pub chosen: Option<CheckEntry>,
    pub wants_scroll_to_chosen: bool,
    pub activity: Activity,
    pub checked_at: Option<Instant>,
    pub backups: Vec<Backup>,
    pub backup_folder: PathBuf,
    pub download_folder: PathBuf,
    pub settings: Settings,
    pub system_language: Language,
    pub log: Vec<String>,
    pub notice: Option<String>,
    /// The app that has to quit before the work can go on.
    pub quit_question: Option<String>,
    pub installation_question: Option<Vec<CheckEntry>>,
    pub wants_search_focus: bool,
    /// Package managers that exist on this Mac.
    pub tools: Tools,
    pub asks_for_restore: Option<Backup>,
    pub source_editor: Option<SourceEditor>,
}

impl Model {
    pub fn is_idle(&self) -> bool {
        self.activity == Activity::Idle
    }

    /// A login is only of use to those who play games from GOG.
    pub fn has_gog_games(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.entry.source == SourceKind::Gog)
    }

    pub fn outdated_count(&self) -> usize {
        self.items.iter().filter(|item| item.is_outdated()).count()
    }

    pub fn selected(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .filter(|item| item.is_selected && item.is_outdated())
    }

    /// The details would otherwise belong to something that is not listed.
    pub fn show(&mut self, page: Page, filter: Option<SourceKind>) {
        if (self.page, self.filter) != (page, filter) {
            self.chosen = None;
        }
        self.page = page;
        self.filter = filter;
    }

    pub fn chosen_item(&self) -> Option<&Item> {
        let chosen = self.chosen.as_ref()?;
        self.items
            .iter()
            .find(|item| is_same_software(&item.entry, chosen))
    }

    pub fn is_chosen(&self, item: &Item) -> bool {
        self.chosen
            .as_ref()
            .is_some_and(|chosen| is_same_software(&item.entry, chosen))
    }

    /// Chooses the next or previous one of the items in the window.
    pub fn move_choice(&mut self, shown: &[usize], is_forward: bool) {
        let current = shown
            .iter()
            .position(|index| self.is_chosen(&self.items[*index]));
        let next = match (current, is_forward) {
            (None, _) => 0,
            (Some(current), true) => (current + 1).min(shown.len().saturating_sub(1)),
            (Some(current), false) => current.saturating_sub(1),
        };
        if let Some(index) = shown.get(next) {
            self.chosen = Some(self.items[*index].entry.clone());
            self.wants_scroll_to_chosen = true;
        }
    }

    pub fn description(&self, entry: &CheckEntry) -> Option<&Description> {
        // Only the catalog has descriptions, but others may use the same name.
        if matches!(
            entry.source,
            SourceKind::HomebrewFormula | SourceKind::Sdkman
        ) {
            return None;
        }
        self.descriptions.get(entry.package.as_deref()?)
    }

    pub fn notes_of(&self, entry: &CheckEntry) -> Option<&Notes> {
        let (_, notes) = self.notes.iter().find(|(known, _)| known == entry)?;
        Some(notes)
    }

    pub fn forget_notes(&mut self, entry: &CheckEntry) {
        self.notes.retain(|(known, _)| known != entry);
    }

    /// Returns the chosen software if its notes still have to be looked up.
    pub fn take_notes_request(&mut self) -> Option<CheckEntry> {
        let entry = self.chosen_item()?.entry.clone();
        if !has_release_notes(entry.source) || self.notes_of(&entry).is_some() {
            return None;
        }
        self.notes.push((entry.clone(), Notes::Loading));
        Some(entry)
    }

    /// Asks before anything is installed. Opening another program is harmless.
    pub fn ask_for_update(&mut self, entry: &CheckEntry, actions: &mut Vec<Action>) {
        if opens_other_program(entry.source) {
            actions.push(Action::Process(Mode::Install, vec![entry.clone()]));
        } else {
            self.installation_question = Some(vec![entry.clone()]);
        }
    }

    /// Old versions of an app, newest first.
    pub fn backups_of(&self, entry: &CheckEntry) -> Vec<Backup> {
        self.backups
            .iter()
            .filter(|backup| entry.path.as_deref() == Some(backup.original_path()))
            .cloned()
            .collect()
    }

    /// The groups that exist on this Mac, with their size.
    pub fn groups(&self) -> Vec<(SourceKind, usize)> {
        let count = |group| {
            let is_member = |item: &&Item| item.entry.source == group;
            self.items.iter().filter(is_member).count()
        };
        GROUPS
            .into_iter()
            .map(|group| (group, count(group)))
            .filter(|(_, count)| *count > 0)
            .collect()
    }

    pub fn clear_selection(&mut self) {
        for item in &mut self.items {
            item.is_selected = false;
        }
    }

    /// Indices of the items of a group that match page and search.
    pub fn visible(&self, group: SourceKind) -> Vec<usize> {
        let search = self.search.trim().to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.entry.source == group)
            .filter(|(_, item)| match self.page {
                Page::Software => self.filter.is_none_or(|filter| filter == group),
                _ => item.is_worth_showing(),
            })
            .filter(|(_, item)| item.entry.name.to_lowercase().contains(&search))
            .map(|(index, _)| index)
            .collect()
    }

    /// Marks the selected items as waiting and returns their entries.
    pub fn start(&mut self, entries: &[CheckEntry]) {
        self.notice = None;
        self.activity = Activity::Working {
            done: 0,
            total: entries.len(),
            is_stopping: false,
        };
        for item in &mut self.items {
            if entries.contains(&item.entry) {
                item.state = ItemState::Waiting;
            }
        }
    }

    pub fn stop(&mut self) {
        if let Activity::Working { is_stopping, .. } = &mut self.activity {
            *is_stopping = true;
        }
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Described(descriptions) => self.descriptions = descriptions,
            Event::Checked(report, tools) => {
                self.tools = tools;
                for warning in &report.warnings {
                    self.add_log(tr!("Warning: {warning}", "Warnung: {warning}"));
                }
                self.notice = (!report.warnings.is_empty()).then(|| {
                    tr!(
                        "Not all sources were reachable, see the log",
                        "Nicht alle Quellen waren erreichbar, siehe Protokoll"
                    )
                });
                self.items = report.entries.into_iter().map(Item::new).collect();
                self.checked_at = Some(Instant::now());
                // The other ones deserve a new attempt.
                self.notes
                    .retain(|(_, notes)| matches!(notes, Notes::Loading | Notes::Found(_)));
            }
            Event::Noted(entry, notes) => {
                self.forget_notes(&entry);
                self.notes.push((entry, notes));
            }
            Event::NotesSkipped(entry) => self.forget_notes(&entry),
            Event::CheckFailed(error) => {
                self.add_log(tr!(
                    "Check failed: {error}",
                    "Prüfung fehlgeschlagen: {error}"
                ));
                self.notice = Some(error);
            }
            Event::Started(entry) => {
                self.add_log(format!("--- {}", entry.name));
                self.set_state(&entry, ItemState::Running(None));
            }
            Event::Progress(entry, progress) => {
                self.set_state(&entry, ItemState::Running(Some(progress)));
            }
            Event::Finished(entry, result) => self.finish(&entry, result),
            Event::QuitQuestion(app) => self.quit_question = Some(app),
            Event::SourceSaved => self.source_editor = None,
            // The dialog stays open, so that a typo is easily corrected.
            Event::SourceRefused(error) => match &mut self.source_editor {
                Some(editor) => editor.error = Some(error),
                None => self.notice = Some(error),
            },
            Event::Backups(backups) => self.backups = backups,
            Event::Log(line) => self.add_log(line),
            Event::Notice(text) => {
                self.add_log(text.clone());
                self.notice = Some(text);
            }
            Event::Idle => {
                self.activity = Activity::Idle;
                self.quit_question = None;
                for item in &mut self.items {
                    if matches!(item.state, ItemState::Waiting | ItemState::Running(_)) {
                        item.state = ItemState::Untouched;
                    }
                }
            }
        }
    }

    fn finish(&mut self, entry: &CheckEntry, result: Result<Success, String>) {
        if let Activity::Working { done, .. } = &mut self.activity {
            *done += 1;
        }
        let state = match &result {
            Ok(success) => ItemState::Done(describe(success)),
            Err(error) => ItemState::Failed(error.clone()),
        };
        if let ItemState::Done(text) | ItemState::Failed(text) = &state {
            self.add_log(format!("{}: {text}", entry.name));
        }
        let is_installed = matches!(
            result,
            Ok(Success::Installed(
                InstallOutcome::Installed { .. }
                    | InstallOutcome::InstalledForNextStart
                    | InstallOutcome::InstalledWithProblem { .. }
            ))
        );
        let Some(item) = self.items.iter_mut().find(|item| item.entry == *entry) else {
            return;
        };
        item.state = state;
        if result.is_ok() {
            item.is_selected = false;
        }
        if is_installed && let UpdateStatus::Outdated { latest, .. } = &item.entry.status {
            item.entry.installed = Some(latest.clone());
            item.entry.status = UpdateStatus::UpToDate;
        }
    }

    fn set_state(&mut self, entry: &CheckEntry, state: ItemState) {
        if let Some(item) = self.items.iter_mut().find(|item| item.entry == *entry) {
            item.state = state;
        }
    }

    fn add_log(&mut self, line: String) {
        self.log.push(line);
        let excess = self.log.len().saturating_sub(MAX_LOG_LINES);
        self.log.drain(..excess);
    }
}

fn describe(success: &Success) -> String {
    match success {
        Success::Downloaded => tr!("Downloaded and verified", "Geladen und geprüft"),
        Success::Installed(InstallOutcome::Installed { .. }) => tr!("Installed", "Installiert"),
        Success::Installed(InstallOutcome::InstalledForNextStart) => tr!(
            "Installed, please restart YaUMM. macOS may ask you to allow it again under \
             Privacy & Security",
            "Installiert, bitte YaUMM neu starten. Eventuell musst du es unter Datenschutz \
             & Sicherheit erneut erlauben"
        ),
        Success::Installed(InstallOutcome::InstalledWithProblem { hint }) => {
            tr!("Installed. {hint}", "Installiert. {hint}")
        }
        Success::Installed(InstallOutcome::HandedOver { hint }) => hint.clone(),
    }
}

#[cfg(test)]
pub mod tests {
    use yaumm_core::check::Reason;

    use super::*;

    pub fn entry(name: &str, source: SourceKind, status: UpdateStatus) -> CheckEntry {
        CheckEntry {
            name: name.to_owned(),
            source,
            package: Some(name.to_lowercase()),
            path: None,
            installed: Some("1.0".to_owned()),
            status,
        }
    }

    pub fn outdated(latest: &str, major: bool) -> UpdateStatus {
        UpdateStatus::Outdated {
            latest: latest.to_owned(),
            major,
        }
    }

    pub fn checked_model() -> Model {
        let mut model = Model::default();
        model.apply(Event::Checked(
            Report {
                entries: vec![
                    entry("Keka", SourceKind::Catalog, outdated("1.6.8", false)),
                    entry("Little Snitch", SourceKind::Catalog, outdated("7.0", true)),
                    entry("Docker", SourceKind::Catalog, UpdateStatus::UpToDate),
                    entry("Xcode", SourceKind::AppStore, outdated("27.4", false)),
                    entry(
                        "gh",
                        SourceKind::HomebrewFormula,
                        outdated("2.108.0", false),
                    ),
                    entry("OpenEmu", SourceKind::Catalog, UpdateStatus::Discontinued),
                    entry(
                        "eM Client",
                        SourceKind::None,
                        UpdateStatus::unknown(Reason::NoSource),
                    ),
                ],
                warnings: Vec::new(),
            },
            all_tools(),
        ));
        model
    }

    pub fn all_tools() -> Tools {
        Tools {
            homebrew: Some(PathBuf::from("/opt/homebrew")),
            sdkman: Some(PathBuf::from("/sdkman")),
        }
    }

    fn selected(model: &Model) -> Vec<&str> {
        model
            .selected()
            .map(|item| item.entry.name.as_str())
            .collect()
    }

    #[test]
    fn major_upgrades_and_other_programs_are_not_preselected() {
        assert_eq!(selected(&checked_model()), ["Keka", "gh"]);
    }

    #[test]
    fn installed_items_become_current_but_stay_visible() {
        let mut model = checked_model();
        let keka = model.items[0].entry.clone();
        model.start(std::slice::from_ref(&keka));
        assert_eq!(model.items[0].state, ItemState::Waiting);
        model.apply(Event::Started(keka.clone()));
        let outcome = InstallOutcome::Installed { backup: None };
        model.apply(Event::Finished(keka, Ok(Success::Installed(outcome))));
        model.apply(Event::Idle);
        assert!(model.is_idle());
        assert_eq!(model.items[0].entry.status, UpdateStatus::UpToDate);
        assert_eq!(model.items[0].entry.installed.as_deref(), Some("1.6.8"));
        assert!(model.visible(SourceKind::Catalog).contains(&0));
        assert_eq!(selected(&model), ["gh"]);
    }

    #[test]
    fn failed_and_downloaded_items_can_still_be_installed() {
        let mut model = checked_model();
        let keka = model.items[0].entry.clone();
        model.start(std::slice::from_ref(&keka));
        model.apply(Event::Finished(keka.clone(), Err("kaputt".to_owned())));
        assert!(model.items[0].is_selected && model.items[0].is_outdated());
        model.apply(Event::Finished(keka, Ok(Success::Downloaded)));
        assert!(model.items[0].is_outdated());
    }

    #[test]
    fn stopping_resets_what_has_not_started() {
        let mut model = checked_model();
        let entries: Vec<CheckEntry> = model.selected().map(|item| item.entry.clone()).collect();
        model.start(&entries);
        model.stop();
        model.apply(Event::Idle);
        assert!(
            model
                .items
                .iter()
                .all(|item| item.state == ItemState::Untouched)
        );
    }

    #[test]
    fn notes_are_requested_once_and_again_after_a_failure() {
        let mut model = checked_model();
        assert_eq!(model.take_notes_request(), None);
        let keka = model.items[0].entry.clone();
        model.chosen = Some(keka.clone());
        assert_eq!(model.take_notes_request(), Some(keka.clone()));
        assert_eq!(model.take_notes_request(), None);
        model.apply(Event::NotesSkipped(keka.clone()));
        assert_eq!(model.take_notes_request(), Some(keka.clone()));
        model.apply(Event::Noted(keka.clone(), Notes::Failed("x".to_owned())));
        assert_eq!(model.take_notes_request(), None);
        let report = Report {
            entries: vec![keka.clone()],
            warnings: Vec::new(),
        };
        model.apply(Event::Checked(report, all_tools()));
        assert_eq!(model.take_notes_request(), Some(keka));
        // Nobody publishes notes for these in a way that YaUMM can read.
        let mut model = checked_model();
        model.chosen = Some(model.items[4].entry.clone());
        assert_eq!(model.take_notes_request(), None);
    }

    #[test]
    fn choice_survives_an_update_and_a_new_source() {
        let mut model = checked_model();
        model.items[0].entry.path = Some(PathBuf::from("/Applications/Keka.app"));
        model.move_choice(&[0, 1], true);
        let keka = &mut model.items[0].entry;
        keka.source = SourceKind::Custom;
        keka.installed = Some("1.6.8".to_owned());
        assert_eq!(model.chosen_item().unwrap().entry.name, "Keka");
    }

    #[test]
    fn choice_moves_through_the_shown_items_only() {
        let mut model = checked_model();
        let name = |model: &Model| model.chosen_item().map(|item| item.entry.name.clone());
        model.move_choice(&[], true);
        assert_eq!(name(&model), None);
        let shown = [0, 1, 4];
        for (is_forward, expected) in [
            (true, "Keka"),
            (true, "Little Snitch"),
            (true, "gh"),
            (true, "gh"),
            (false, "Little Snitch"),
            (false, "Keka"),
            (false, "Keka"),
        ] {
            model.move_choice(&shown, is_forward);
            assert_eq!(name(&model).as_deref(), Some(expected));
        }
    }

    #[test]
    fn all_software_can_be_limited_to_one_source() {
        let mut model = checked_model();
        model.filter = Some(SourceKind::AppStore);
        // The updates are always complete.
        assert_eq!(model.visible(SourceKind::Catalog).len(), 2);
        model.page = Page::Software;
        assert!(model.visible(SourceKind::Catalog).is_empty());
        assert_eq!(model.visible(SourceKind::AppStore).len(), 1);
    }

    #[test]
    fn search_and_page_limit_the_list() {
        let mut model = checked_model();
        assert_eq!(model.visible(SourceKind::Catalog).len(), 2);
        model.page = Page::Software;
        assert_eq!(model.visible(SourceKind::Catalog).len(), 4);
        model.search = " SNITCH ".to_owned();
        assert_eq!(model.visible(SourceKind::Catalog), [1]);
    }
}

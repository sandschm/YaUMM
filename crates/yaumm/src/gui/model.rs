//! What the window shows, without any drawing.

use std::path::PathBuf;

use yaumm_core::check::{CheckEntry, Report, SourceKind, UpdateStatus};
use yaumm_core::download::Progress;
use yaumm_core::i18n::Language;
use yaumm_core::install::{Backup, InstallOutcome};
use yaumm_core::settings::{Settings, Theme};
use yaumm_core::tr;

use crate::tools::Tools;

const MAX_LOG_LINES: usize = 5000;

/// Groups in the order in which they are shown.
pub const GROUPS: [SourceKind; 10] = [
    SourceKind::Catalog,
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
    ShowInFinder(PathBuf),
    GogLogin,
    GogStatus,
    GogLogout,
}

/// What the background work reports.
#[derive(Debug)]
pub enum Event {
    Checked(Report, Tools),
    CheckFailed(String),
    Started(CheckEntry),
    Progress(CheckEntry, Progress),
    Finished(CheckEntry, Result<Success, String>),
    QuitQuestion(String),
    Backups(Vec<Backup>),
    Log(String),
    Notice(String),
    Idle,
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

    pub fn is_major(&self) -> bool {
        matches!(
            self.entry.status,
            UpdateStatus::Outdated { major: true, .. }
        )
    }

    /// Finished items stay visible until the next check.
    fn is_worth_showing(&self) -> bool {
        self.is_outdated() || self.state != ItemState::Untouched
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

#[derive(Debug, Default)]
pub struct Model {
    pub page: Page,
    pub search: String,
    pub items: Vec<Item>,
    pub activity: Activity,
    pub was_checked: bool,
    pub backups: Vec<Backup>,
    pub backup_folder: PathBuf,
    pub download_folder: PathBuf,
    pub settings: Settings,
    pub system_language: Language,
    pub log: Vec<String>,
    pub notice: Option<String>,
    /// The app that has to quit before the work can go on.
    pub quit_question: Option<String>,
    pub asks_for_installation: bool,
    pub wants_search_focus: bool,
    /// Package managers that exist on this Mac.
    pub tools: Tools,
    pub asks_for_restore: Option<Backup>,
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
            .filter(|(_, item)| self.page == Page::Software || item.is_worth_showing())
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
                self.was_checked = true;
            }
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
                InstallOutcome::Installed { .. } | InstallOutcome::InstalledWithProblem { .. }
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
    fn search_and_page_limit_the_list() {
        let mut model = checked_model();
        assert_eq!(model.visible(SourceKind::Catalog).len(), 2);
        model.page = Page::Software;
        assert_eq!(model.visible(SourceKind::Catalog).len(), 4);
        model.search = " SNITCH ".to_owned();
        assert_eq!(model.visible(SourceKind::Catalog), [1]);
    }
}

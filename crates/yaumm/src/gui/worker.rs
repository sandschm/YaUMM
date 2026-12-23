//! Does the slow work in the background, so that the window stays responsive.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use eframe::egui;
use yaumm_core::check::CheckEntry;
use yaumm_core::download::Progress;
use yaumm_core::fetch::FetchedFile;
use yaumm_core::install::{Backup, LoggingRunner};
use yaumm_core::tr;

use super::model::{Event, Mode, Success};
use crate::download_command::describe;
use crate::gog_commands;
use crate::processing::{Observer, Processor};
use crate::wiring::{self, Environment};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub enum Task {
    Check,
    Process(Mode, Vec<CheckEntry>),
    Restore(Backup),
    GogLogin,
    GogStatus,
    GogLogout,
}

/// The window's end of the connection to the background thread.
pub struct Worker {
    tasks: Sender<Task>,
    answers: Sender<bool>,
    events: Receiver<Event>,
    is_stopping: Arc<AtomicBool>,
}

impl Worker {
    pub fn start(context: egui::Context) -> Self {
        let (tasks, task_receiver) = mpsc::channel();
        let (answers, answer_receiver) = mpsc::channel();
        let (event_sender, events) = mpsc::channel();
        let is_stopping = Arc::new(AtomicBool::new(false));
        let background = Background {
            reporter: Reporter {
                events: event_sender,
                context,
            },
            answers: answer_receiver,
            is_stopping: is_stopping.clone(),
            environment: None,
        };
        thread::spawn(move || background.run(&task_receiver));
        Self {
            tasks,
            answers,
            events,
            is_stopping,
        }
    }

    pub fn send(&self, task: Task) {
        self.is_stopping.store(false, Ordering::Relaxed);
        // Fails only if the thread is gone, i.e. while the window closes.
        let _ = self.tasks.send(task);
    }

    /// Finishes the current update and skips the remaining ones.
    pub fn stop(&self) {
        self.is_stopping.store(true, Ordering::Relaxed);
    }

    pub fn answer(&self, may_quit: bool) {
        let _ = self.answers.send(may_quit);
    }

    pub fn events(&self) -> impl Iterator<Item = Event> {
        self.events.try_iter()
    }
}

#[derive(Clone)]
struct Reporter {
    events: Sender<Event>,
    context: egui::Context,
}

impl Reporter {
    fn send(&self, event: Event) {
        let _ = self.events.send(event);
        self.context.request_repaint();
    }
}

struct Background {
    reporter: Reporter,
    answers: Receiver<bool>,
    is_stopping: Arc<AtomicBool>,
    environment: Option<Environment>,
}

impl Background {
    fn run(mut self, tasks: &Receiver<Task>) {
        for task in tasks {
            let result = match task {
                Task::Check => {
                    self.check();
                    Ok(())
                }
                Task::Process(mode, entries) => self.process(mode, &entries),
                Task::Restore(backup) => self.restore(&backup).map(|()| self.check()),
                Task::GogLogin => gog_commands::log_in()
                    .map(|()| self.notify(tr!("Signed in to GOG", "Bei GOG angemeldet"))),
                Task::GogStatus => wiring::gog_session()
                    .and_then(|session| Ok(session.access_token()?))
                    .map(|_| {
                        self.notify(tr!(
                            "The GOG sign-in is valid",
                            "Die Anmeldung bei GOG ist gültig"
                        ))
                    }),
                Task::GogLogout => wiring::gog_session()
                    .and_then(|session| Ok(session.logout()?))
                    .map(|()| {
                        self.notify(tr!(
                            "The GOG sign-in was removed",
                            "Die Anmeldung bei GOG wurde entfernt"
                        ))
                    }),
            };
            if let Err(error) = result {
                self.notify(format!("{error}"));
            }
            self.report_backups();
            self.reporter.send(Event::Idle);
        }
    }

    fn check(&mut self) {
        match Environment::load() {
            Ok(environment) => {
                let tools = environment.tools().clone();
                self.reporter
                    .send(Event::Checked(environment.check(), tools));
                self.environment = Some(environment);
            }
            Err(error) => self.reporter.send(Event::CheckFailed(format!("{error}"))),
        }
    }

    fn process(&self, mode: Mode, entries: &[CheckEntry]) -> anyhow::Result<()> {
        let environment = self.environment.as_ref().with_context(|| {
            tr!(
                "Nothing has been checked yet",
                "Es wurde noch nicht geprüft"
            )
        })?;
        let reporter = self.reporter.clone();
        let runner = LoggingRunner::new(move |line| reporter.send(Event::Log(line)));
        let processor = Processor::new(
            environment.update_fetcher(wiring::download_directory()?)?,
            environment.update_installer(runner, false)?,
        );
        for entry in entries {
            if self.is_stopping.load(Ordering::Relaxed) {
                break;
            }
            self.reporter.send(Event::Started(entry.clone()));
            let mut observer = WindowObserver {
                entry,
                background: self,
                last_progress: None,
            };
            let result = match mode {
                Mode::Download => processor
                    .download(entry, &mut observer)
                    .map(|_| Success::Downloaded),
                Mode::Install => processor
                    .install(entry, &mut observer)
                    .map(Success::Installed),
            };
            let result = result.map_err(|error| format!("{error}"));
            self.reporter.send(Event::Finished(entry.clone(), result));
        }
        Ok(())
    }

    fn restore(&self, backup: &Backup) -> anyhow::Result<()> {
        wiring::app_replacer()?.restore(backup)?;
        let version = backup.version().unwrap_or("-");
        self.notify(tr!(
            "{} {version} is installed again",
            "{} {version} ist wieder installiert",
            backup.name()
        ));
        Ok(())
    }

    fn report_backups(&self) {
        if let Ok(store) = wiring::backup_store() {
            self.reporter.send(Event::Backups(store.list()));
        }
    }

    fn notify(&self, text: String) {
        self.reporter.send(Event::Notice(text));
    }
}

struct WindowObserver<'a> {
    entry: &'a CheckEntry,
    background: &'a Background,
    last_progress: Option<Instant>,
}

impl Observer for WindowObserver<'_> {
    fn progress(&mut self, progress: Progress) {
        let is_recent = self
            .last_progress
            .is_some_and(|last| last.elapsed() < PROGRESS_INTERVAL);
        if !is_recent {
            self.last_progress = Some(Instant::now());
            let event = Event::Progress(self.entry.clone(), progress);
            self.background.reporter.send(event);
        }
    }

    fn fetched(&mut self, files: &[FetchedFile]) {
        for file in files {
            let reporter = &self.background.reporter;
            reporter.send(Event::Log(file.path.display().to_string()));
            reporter.send(Event::Log(describe(file)));
        }
    }

    /// Waits until the user has answered in the window.
    fn may_quit(&mut self, app: &str) -> anyhow::Result<bool> {
        // An answer that came too late must not decide about the next app.
        while self.background.answers.try_recv().is_ok() {}
        let question = Event::QuitQuestion(app.to_owned());
        self.background.reporter.send(question);
        self.background
            .answers
            .recv()
            .with_context(|| tr!("The window was closed", "Das Fenster wurde geschlossen"))
    }
}

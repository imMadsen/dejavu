//! The state of the view and what keys do to it.

use std::cell::RefCell;
use std::rc::Rc;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::ListState;

use super::gate::ApprovalGate;
use super::question::QuestionGate;
use super::run_view::RunView;
use super::targets::TargetPicker;
use crate::launcher::{Catalog, RunRequest};
use crate::record::{RunRecord, SavedRun};

pub enum Screen {
    Home,
    Targets,
    Run,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HomeFocus {
    Jobs,
    Runs,
}

/// A run in the home list: the live one has no id until it is saved.
pub struct RunEntry {
    pub id: Option<String>,
    pub record: Rc<RefCell<RunRecord>>,
}

/// The run going on, and its gate in step mode.
pub struct LiveState {
    pub record: Rc<RefCell<RunRecord>>,
    pub gate: Option<Rc<ApprovalGate>>,
}

/// What the view asks of the loop that drives it.
pub enum AppAction {
    Nothing,
    Quit,
    Launch(RunRequest),
    DeleteRun(String),
    ClearRuns,
}

/// A key that does something only when pressed twice in a row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Quit,
    DeleteRun,
    ClearRuns,
}

pub struct App {
    pub catalog: Catalog,
    pub runs: Vec<RunEntry>,
    pub screen: Screen,
    pub focus: HomeFocus,
    pub jobs: ListState,
    pub run_list: ListState,
    pub targets: Option<TargetPicker>,
    pub view: Option<RunView>,
    pub live: Option<LiveState>,
    pub message: Option<String>,
    pub asked: Option<Asked>,
    /// Whether the next run steps through, as last chosen.
    pub stepping: bool,
    /// The questions of the live run, which take every key while one is open.
    pub questions: Rc<QuestionGate>,
}

impl App {
    pub fn new(catalog: Catalog, saved: Vec<SavedRun>, questions: Rc<QuestionGate>) -> Self {
        let mut app = Self {
            catalog,
            runs: Vec::new(),
            screen: Screen::Home,
            focus: HomeFocus::Jobs,
            jobs: ListState::default().with_selected(Some(0)),
            run_list: ListState::default().with_selected(Some(0)),
            targets: None,
            view: None,
            live: None,
            message: None,
            asked: None,
            stepping: false,
            questions,
        };
        app.set_saved(saved);
        app
    }

    /// Replace the saved runs in the list, keeping the live one on top.
    pub fn set_saved(&mut self, saved: Vec<SavedRun>) {
        self.runs.retain(|entry| entry.id.is_none() && entry.record.borrow().is_live());
        self.runs.extend(saved.into_iter().map(|run| RunEntry {
            id: Some(run.id),
            record: Rc::new(RefCell::new(run.record)),
        }));
        let last = self.runs.len().saturating_sub(1);
        if self.run_list.selected().is_some_and(|index| index > last) {
            self.run_list.select(Some(last));
        }
    }

    /// Show a run that just started.
    pub fn start_live(&mut self, record: Rc<RefCell<RunRecord>>, gate: Option<Rc<ApprovalGate>>) {
        self.runs.insert(
            0,
            RunEntry {
                id: None,
                record: Rc::clone(&record),
            },
        );
        self.view = Some(RunView::new(Rc::clone(&record), gate.clone()));
        self.live = Some(LiveState { record, gate });
        self.screen = Screen::Run;
    }

    /// The live run ended and was saved as `id`.
    pub fn end_live(&mut self, id: String) {
        self.live = None;
        if let Some(view) = &mut self.view {
            view.gate = None;
        }
        if let Some(entry) = self.runs.iter_mut().find(|entry| entry.id.is_none()) {
            entry.id = Some(id);
        }
    }

    pub fn open_saved(&mut self, saved: SavedRun) {
        let record = Rc::new(RefCell::new(saved.record));
        self.view = Some(RunView::new(record, None));
        self.screen = Screen::Run;
    }

    pub fn key(&mut self, key: KeyEvent) -> AppAction {
        if key.kind == KeyEventKind::Release {
            return AppAction::Nothing;
        }
        let asked = self.asked.take();
        self.message = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return AppAction::Quit;
        }
        if self.questions.is_asking() {
            self.questions.key(key);
            return AppAction::Nothing;
        }
        // On the target screen, q is typed into the limit.
        if key.code == KeyCode::Char('q') && !matches!(self.screen, Screen::Targets) {
            if self.live.is_none() || asked == Some(Asked::Quit) {
                return AppAction::Quit;
            }
            self.asked = Some(Asked::Quit);
            self.message = Some("a run is going on: q again stops it and quits".to_owned());
            return AppAction::Nothing;
        }
        match self.screen {
            Screen::Home => self.home_key(key, asked),
            Screen::Targets => self.targets_key(key),
            Screen::Run => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Backspace) {
                    self.screen = Screen::Home;
                } else if let Some(view) = &mut self.view {
                    self.message = view.key(key);
                }
                AppAction::Nothing
            }
        }
    }

    #[expect(clippy::wildcard_enum_match_arm, reason = "other keys do nothing")]
    fn home_key(&mut self, key: KeyEvent, asked: Option<Asked>) -> AppAction {
        let (list, len) = match self.focus {
            HomeFocus::Jobs => (&mut self.jobs, self.catalog.jobs.len()),
            HomeFocus::Runs => (&mut self.run_list, self.runs.len()),
        };
        match key.code {
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                self.focus = match self.focus {
                    HomeFocus::Jobs => HomeFocus::Runs,
                    HomeFocus::Runs => HomeFocus::Jobs,
                };
            }
            KeyCode::Up | KeyCode::Char('k') => list.select_previous(),
            KeyCode::Down | KeyCode::Char('j') if list.selected().is_some_and(|index| index + 1 < len) => {
                list.select_next();
            }
            KeyCode::Enter => return self.open_selected(),
            KeyCode::Char('x') | KeyCode::Delete if self.focus == HomeFocus::Runs => {
                return self.delete_selected(asked);
            }
            KeyCode::Char('X') if self.focus == HomeFocus::Runs => {
                if asked == Some(Asked::ClearRuns) {
                    return AppAction::ClearRuns;
                }
                self.asked = Some(Asked::ClearRuns);
                self.message = Some("X again deletes every saved run".to_owned());
            }
            _ => {}
        }
        AppAction::Nothing
    }

    fn delete_selected(&mut self, asked: Option<Asked>) -> AppAction {
        let selected = self.run_list.selected().and_then(|index| self.runs.get(index));
        let Some(entry) = selected else {
            return AppAction::Nothing;
        };
        let Some(id) = &entry.id else {
            self.message = Some("the run going on cannot be deleted".to_owned());
            return AppAction::Nothing;
        };
        if asked == Some(Asked::DeleteRun) {
            return AppAction::DeleteRun(id.clone());
        }
        self.asked = Some(Asked::DeleteRun);
        self.message = Some(format!("x again deletes run {id}"));
        AppAction::Nothing
    }

    fn open_selected(&mut self) -> AppAction {
        match self.focus {
            HomeFocus::Jobs => {
                let selected = self.jobs.selected().and_then(|index| self.catalog.jobs.get(index));
                if let Some(job) = selected {
                    self.targets = Some(TargetPicker::new(&job.name, &self.catalog, self.stepping));
                    self.screen = Screen::Targets;
                }
            }
            HomeFocus::Runs => {
                let selected = self.run_list.selected().and_then(|index| self.runs.get(index));
                if let Some(entry) = selected {
                    let gate = self
                        .live
                        .as_ref()
                        .filter(|live| Rc::ptr_eq(&live.record, &entry.record))
                        .and_then(|live| live.gate.clone());
                    self.view = Some(RunView::new(Rc::clone(&entry.record), gate));
                    self.screen = Screen::Run;
                }
            }
        }
        AppAction::Nothing
    }

    #[expect(clippy::wildcard_enum_match_arm, reason = "other keys do nothing")]
    fn targets_key(&mut self, key: KeyEvent) -> AppAction {
        let Some(picker) = &mut self.targets else {
            self.screen = Screen::Home;
            return AppAction::Nothing;
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return if key.code == KeyCode::Char('y') { self.launch() } else { AppAction::Nothing };
        }
        let len = picker.items.len();
        match key.code {
            KeyCode::Esc => self.screen = Screen::Home,
            KeyCode::Up => picker.cursor.select_previous(),
            KeyCode::Down if picker.cursor.selected().is_some_and(|index| index + 1 < len) => {
                picker.cursor.select_next();
            }
            KeyCode::Char(' ') | KeyCode::Enter => picker.toggle(),
            KeyCode::Tab | KeyCode::BackTab => {
                picker.stepping = !picker.stepping;
                self.stepping = picker.stepping;
            }
            KeyCode::Backspace => picker.erase(),
            KeyCode::Char(typed) => picker.type_char(typed),
            _ => {}
        }
        AppAction::Nothing
    }

    fn launch(&mut self) -> AppAction {
        if self.live.is_some() {
            self.message = Some("a run is going on already; wait for it to end".to_owned());
            return AppAction::Nothing;
        }
        let Some(picker) = &self.targets else {
            return AppAction::Nothing;
        };
        let unknown = picker.unknown();
        if !unknown.is_empty() {
            self.message = Some(format!("no host or tag named {}", unknown.join(", ")));
            return AppAction::Nothing;
        }
        AppAction::Launch(picker.request())
    }
}

//! Looking at one run, one host at a time.

use std::cell::RefCell;
use std::rc::Rc;

use dejavu::StepVerdict;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::widgets::ListState;

use super::gate::ApprovalGate;
use crate::record::RunRecord;

/// What the log of a host shows.
#[derive(Clone, Copy)]
pub struct LogOptions {
    /// The step headers and their diffs.
    pub steps: bool,
    pub diffs: bool,
    pub commands: CommandDetail,
}

/// How much the log shows of the commands each step ran on the host, such as
/// the `mktemp` and `mv` behind writing a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommandDetail {
    Hidden,
    Listed,
    WithOutput,
}

pub struct RunView {
    pub record: Rc<RefCell<RunRecord>>,
    /// Set while the run goes on in step mode.
    pub gate: Option<Rc<ApprovalGate>>,
    pub hosts: ListState,
    /// The first line of the log shown.
    pub scroll: usize,
    pub hscroll: u16,
    /// Keep the end of the log in view as it grows.
    pub follow: bool,
    pub options: LogOptions,
}

impl RunView {
    pub fn new(record: Rc<RefCell<RunRecord>>, gate: Option<Rc<ApprovalGate>>) -> Self {
        Self {
            record,
            gate,
            hosts: ListState::default().with_selected(Some(0)),
            scroll: 0,
            hscroll: 0,
            follow: true,
            options: LogOptions {
                steps: true,
                diffs: true,
                commands: CommandDetail::Hidden,
            },
        }
    }

    pub fn selected_host(&self) -> Option<String> {
        let record = self.record.borrow();
        let index = self.hosts.selected()?;
        record.hosts.get(index).map(|host| host.name.clone())
    }

    /// Handle a key meant for this view. A message to show, if any.
    #[expect(clippy::wildcard_enum_match_arm, reason = "other keys do nothing")]
    pub fn key(&mut self, key: KeyEvent) -> Option<String> {
        let host_count = self.record.borrow().hosts.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.select_host(|index| index.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => {
                self.select_host(|index| (index + 1).min(host_count.saturating_sub(1)));
            }
            KeyCode::PageUp | KeyCode::Char('K') => self.scroll_by(-10),
            KeyCode::PageDown | KeyCode::Char('J') => self.scroll_by(10),
            KeyCode::Home | KeyCode::Char('g') => {
                self.scroll = 0;
                self.follow = false;
            }
            KeyCode::End | KeyCode::Char('G') => self.follow = true,
            KeyCode::Left | KeyCode::Char('h') => self.hscroll = self.hscroll.saturating_sub(8),
            KeyCode::Right | KeyCode::Char('l') => self.hscroll = self.hscroll.saturating_add(8),
            KeyCode::Char('s') => self.options.steps = !self.options.steps,
            KeyCode::Char('d') => self.options.diffs = !self.options.diffs,
            KeyCode::Char('c') => self.options.commands = match self.options.commands {
                CommandDetail::Hidden => CommandDetail::Listed,
                CommandDetail::Listed | CommandDetail::WithOutput => CommandDetail::Hidden,
            },
            KeyCode::Char('o') => self.options.commands = match self.options.commands {
                CommandDetail::WithOutput => CommandDetail::Listed,
                CommandDetail::Hidden | CommandDetail::Listed => CommandDetail::WithOutput,
            },
            KeyCode::Char('y') => return self.answer(StepVerdict::Apply),
            KeyCode::Char('n') => return self.answer(StepVerdict::Stop),
            KeyCode::Char('a') => return self.approve_all(),
            _ => {}
        }
        None
    }

    fn select_host<TMove: Fn(usize) -> usize>(&mut self, move_by: TMove) {
        let index = move_by(self.hosts.selected().unwrap_or(0));
        self.hosts.select(Some(index));
        self.scroll = 0;
        self.hscroll = 0;
        self.follow = true;
    }

    const fn scroll_by(&mut self, lines: isize) {
        self.scroll = self.scroll.saturating_add_signed(lines);
        // Drawing clamps the scroll and sets `follow` again at the end.
        self.follow = false;
    }

    fn answer(&mut self, verdict: StepVerdict) -> Option<String> {
        let gate = Rc::clone(self.gate.as_ref()?);
        let host = self.selected_host()?;
        let stopping = matches!(verdict, StepVerdict::Stop);
        if !gate.answer(&host, verdict) {
            return if self.select_waiting(&gate) {
                None
            } else {
                Some(format!("{host} is not waiting for approval"))
            };
        }
        if stopping {
            return Some("stopping the run on every host".to_owned());
        }
        self.select_waiting(&gate);
        None
    }

    /// Select the next host that waits for approval, if any.
    fn select_waiting(&mut self, gate: &ApprovalGate) -> bool {
        let waiting = gate.waiting_hosts();
        let next = {
            let record = self.record.borrow();
            let start = self.hosts.selected().unwrap_or(0);
            let count = record.hosts.len();
            (1..=count)
                .map(|offset| (start + offset) % count)
                .find(|&index| {
                    record
                        .hosts
                        .get(index)
                        .is_some_and(|host| waiting.contains(&host.name))
                })
        };
        let Some(index) = next else {
            return false;
        };
        self.select_host(|_| index);
        true
    }

    fn approve_all(&self) -> Option<String> {
        let gate = self.gate.as_ref()?;
        let waiting = gate.waiting_hosts();
        for host in &waiting {
            gate.answer(host, StepVerdict::Apply);
        }
        waiting
            .is_empty()
            .then(|| "no host is waiting for approval".to_owned())
    }
}

//! The hooks every run gets: they keep a [`RunRecord`], let a [`StepGate`]
//! approve steps, and tell a [`RunObserver`] what happened.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use dejavu::{BoxFuture, CommandHook, HostCommand, HostCommandOutput, StepChange, StepHook, StepVerdict};
use dejavu_std::PrintHook;

use crate::record::{CommandRecord, RunRecord, StepRecord, StepState};

/// Decides whether a step is applied, such as by asking the user.
pub trait StepGate {
    /// Whether to apply `step` on `host`. Several hosts may ask at once.
    fn decide<'a>(&'a self, host: &'a str, step: StepRecord) -> BoxFuture<'a, Result<StepVerdict>>;
}

/// Sees a run as it is recorded.
pub trait RunObserver {
    /// A step is about to be applied on `host`, or waits for approval.
    fn step(&self, _host: &str, _step: &StepRecord) {}

    /// A command ran on `host`.
    fn command(&self, _host: &str, _command: &CommandRecord) {}

    /// The job on `host` printed `message`.
    fn print(&self, _host: &str, _message: &str) {}

    /// The record changed.
    fn updated(&self) {}
}

/// Records a run into a shared [`RunRecord`].
pub struct Recorder {
    record: Rc<RefCell<RunRecord>>,
    gate: Option<Rc<dyn StepGate>>,
    observer: Rc<dyn RunObserver>,
}

impl Recorder {
    pub fn new(record: Rc<RefCell<RunRecord>>, gate: Option<Rc<dyn StepGate>>, observer: Rc<dyn RunObserver>) -> Self {
        Self { record, gate, observer }
    }

    fn set_state(&self, host: &str, state: StepState) {
        if let Some(host) = self.record.borrow_mut().host_mut(host) {
            host.set_last_state(state);
        }
        self.observer.updated();
    }
}

impl StepHook for Recorder {
    fn before_step<'a>(&'a self, host: &'a str, change: &'a StepChange) -> BoxFuture<'a, Result<StepVerdict>> {
        Box::pin(async move {
            let state = if self.gate.is_some() {
                StepState::Waiting
            } else {
                StepState::Applying
            };
            let step = StepRecord::new(change, state);
            self.observer.step(host, &step);
            let asked = self.gate.as_ref().map(|gate| (Rc::clone(gate), step.clone()));
            if let Some(record) = self.record.borrow_mut().host_mut(host) {
                record.push_step(step);
            }
            self.observer.updated();

            let Some((gate, step)) = asked else {
                return Ok(StepVerdict::Apply);
            };
            let verdict = gate.decide(host, step).await?;
            let state = match verdict {
                StepVerdict::Apply => StepState::Applying,
                StepVerdict::Stop => StepState::Declined,
            };
            self.set_state(host, state);
            Ok(verdict)
        })
    }

    fn after_step(&self, host: &str, _summary: &str, changed: bool) {
        self.set_state(host, StepState::Applied { changed });
    }
}

impl CommandHook for Recorder {
    fn after_command(&self, host: &str, command: &HostCommand, output: &HostCommandOutput) {
        let command = CommandRecord::new(command, output);
        self.observer.command(host, &command);
        if let Some(record) = self.record.borrow_mut().host_mut(host) {
            record.push_command(command);
        }
        self.observer.updated();
    }
}

impl PrintHook for Recorder {
    fn print(&self, host: &str, message: &str) {
        self.observer.print(host, message);
        if let Some(record) = self.record.borrow_mut().host_mut(host) {
            record.push_print(message);
        }
        self.observer.updated();
    }
}

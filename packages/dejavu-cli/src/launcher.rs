//! What the front ends need from the inventory, as plain names.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use dejavu::BoxFuture;
use dejavu_std::QuestionHook;

use crate::record::RunRecord;
use crate::recorder::{RunObserver, StepGate};

/// The names of an inventory's jobs and hosts.
pub struct Catalog {
    pub jobs: Vec<CatalogJob>,
    pub hosts: Vec<CatalogHost>,
    /// The names of its tags, in its order. The first [`Self::standard_count`]
    /// are those every inventory has: global, local and remote.
    pub tags: Vec<String>,
    pub standard_count: usize,
}

pub struct CatalogJob {
    pub name: String,
    /// The short type names of the configs it reads.
    pub configs: Vec<String>,
}

pub struct CatalogHost {
    pub name: String,
    pub tags: Vec<String>,
}

/// A job to run, and where.
#[derive(Clone)]
pub struct RunRequest {
    pub job: String,
    /// Hosts or tags to run on; all hosts if empty.
    pub limit: Vec<String>,
    /// Whether each step waits for approval.
    pub stepping: bool,
}

/// A run that has started: its record fills in as `done` is polled.
pub struct LiveRun<'a> {
    pub record: Rc<RefCell<RunRecord>>,
    /// Ends when the run does, with the record finished.
    pub done: BoxFuture<'a, ()>,
}

/// Starts runs on an inventory.
pub trait Launcher {
    fn catalog(&self) -> Catalog;

    /// Start `request`. Nothing runs until `done` is polled. `questions`
    /// asks what was not answered on the command line.
    ///
    /// # Errors
    ///
    /// If the request names an unknown job, host or tag.
    fn launch(
        &self,
        request: &RunRequest,
        gate: Option<Rc<dyn StepGate>>,
        questions: Rc<dyn QuestionHook>,
        observer: Rc<dyn RunObserver>,
    ) -> Result<LiveRun<'_>>;
}

use std::any::Any;
use std::rc::Rc;

use anyhow::Result;

use crate::command::{HostCommand, HostCommandOutput};
use crate::job::BoxFuture;
use crate::step::{StepChange, StepVerdict};

/// Called before every step on every host, such as to show it and wait for the
/// user. Several hosts may call it at the same time.
pub trait StepHook {
    /// Decide whether `change` is applied on `host`.
    fn before_step<'a>(&'a self, host: &'a str, change: &'a StepChange) -> BoxFuture<'a, Result<StepVerdict>>;

    /// The step `summary` was applied on `host`, and `changed` it or not.
    fn after_step(&self, _host: &str, _summary: &str, _changed: bool) {}
}

/// Called after every command that runs on a host, with its output.
pub trait CommandHook {
    /// See `command` and its `output` on `host`.
    fn after_command(&self, host: &str, command: &HostCommand, output: &HostCommandOutput);
}

/// What sees a run as it happens.
#[derive(Default)]
pub struct Hooks {
    /// Sees every step before it is applied.
    pub step: Option<Rc<dyn StepHook>>,
    /// Sees every command that runs on a host, and its output.
    pub command: Option<Rc<dyn CommandHook>>,
    /// Anything else a job can look up by its type with
    /// [`JobContext::extension`](crate::JobContext::extension), such as
    /// the answers to its questions.
    pub extensions: Vec<Rc<dyn Any>>,
}

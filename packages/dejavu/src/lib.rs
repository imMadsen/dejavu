//! An engine that runs jobs over SSH on many hosts at once.
#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

// The derive writes `::dejavu::...`, which this crate's own tests need.
#[cfg(test)]
extern crate self as dejavu;

mod command;
mod config;
mod engine;
mod context;
mod hooks;
mod hosts;
mod into_job;
mod inventory;
mod job;
mod report;
mod secret;
mod shared;
mod ssh;
mod step;
mod sync;
mod tags;
mod vars;

pub use command::{HostCommand, HostCommandOutput, HostExitStatus, quote};
pub use config::FromArg;
pub use dejavu_derive::Config;
pub use engine::Dejavu;
pub use context::JobContext;
pub use hooks::{CommandHook, Hooks, StepHook};
pub use into_job::IntoJob;
pub use inventory::{AnyOverride, Inventory, InventoryHost, OverrideTarget};
pub use job::{BoxFuture, Job, Stopped};
pub use report::{HostNotice, HostReport, JobOutcome, RunReport};
pub use secret::{MASK, Secret, TextValue, has_secret, mask};
pub use shared::Shared;
pub use ssh::{LearnedHostKey, SshClient, SshConfig};
pub use step::{Step, StepChange, StepOutcome, StepPreview, StepVerdict};
pub use tags::{AnyTag, Global, Local, Remote, Tag};
pub use vars::{Config, ConfigOverride, Explanation, Vars, short_type_name};

/// What the macros of this crate use. Not part of its API.
#[doc(hidden)]
pub mod __private {
    pub use crate::config::no_field;
    pub use crate::hosts::{kebab_case, location_tag};
    pub use anyhow::Result;
}

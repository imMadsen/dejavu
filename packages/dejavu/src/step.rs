//! Steps: the changes a job makes, described so they can be shown first.

use anyhow::Result;

use crate::ssh::SshClient;

/// One change to a host, such as writing a file.
#[expect(
    async_fn_in_trait,
    reason = "jobs run on one task, so step futures need not be Send"
)]
pub trait Step {
    /// What the step gives back to the job.
    type Output;

    /// One line that says what the step does, such as `file /etc/motd (contents)`.
    fn summary(&self) -> String;

    /// The state on the host before and after the step, for a
    /// [`StepHook`](crate::StepHook) to show. Only called when a hook is set.
    /// `None` if there is nothing to show.
    async fn preview(&self, _client: &SshClient) -> Result<Option<StepPreview>> {
        Ok(None)
    }

    /// Whether to keep what the step reads and writes out of the log: no
    /// preview is made, and the output of its commands and the details of its
    /// error are hidden. The summary, the commands and how they ended are
    /// still logged. Not needed for a [`Secret`](crate::Secret), which is
    /// masked by itself.
    fn no_log(&self) -> bool {
        false
    }

    /// Make the change on the host.
    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<Self::Output>>;
}

/// The state of a host before and after a step, as text to diff.
pub struct StepPreview {
    /// The state before the step; `None` if there is nothing yet.
    pub before: Option<String>,
    /// The state after the step; `None` if nothing will be left.
    pub after: Option<String>,
}

/// What applying a step did.
pub struct StepOutcome<TOutput> {
    /// What the step gives back to the job.
    pub output: TOutput,
    /// Whether the host changed, which the run's report counts.
    pub changed: bool,
}

/// A step about to be applied on a host, as a [`StepHook`](crate::StepHook) sees it.
pub struct StepChange {
    /// What the step does.
    pub summary: String,
    /// The state before and after it, if the step can tell.
    pub preview: Option<StepPreview>,
}

/// What a [`StepHook`](crate::StepHook) decides about a step.
pub enum StepVerdict {
    /// Apply the step and go on.
    Apply,
    /// Stop the run.
    Stop,
}

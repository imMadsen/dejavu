use dejavu::{HostCommand, HostCommandOutput, StepChange};
use serde::{Deserialize, Serialize};

use super::HostOutcome;

/// Everything that happened on one host during a run.
#[derive(Serialize, Deserialize)]
pub struct HostRecord {
    pub name: String,
    pub steps: Vec<StepRecord>,
    /// Commands not yet part of a step: those that preview the next one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose: Vec<CommandRecord>,
    /// What the job printed, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prints: Vec<PrintRecord>,
    /// `None` while the run goes on.
    pub outcome: Option<HostOutcome>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<String>,
}

/// One step on a host, with the commands that previewed and applied it.
#[derive(Clone, Serialize, Deserialize)]
pub struct StepRecord {
    pub summary: String,
    pub preview: Option<PreviewRecord>,
    pub state: StepState,
    pub commands: Vec<CommandRecord>,
}

/// A message the job printed on a host.
#[derive(Clone, Serialize, Deserialize)]
pub struct PrintRecord {
    /// How many steps the host had begun when it was printed: it is shown
    /// after those, before the next.
    pub after_steps: usize,
    pub message: String,
}

/// The state before and after a step, as text to diff.
#[derive(Clone, Serialize, Deserialize)]
pub struct PreviewRecord {
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Waiting for someone to approve it.
    Waiting,
    Applying,
    Applied { changed: bool },
    /// Not applied: the run was stopped before it.
    Declined,
    /// Applying it failed.
    Failed,
}

/// One command run on a host, and what it gave back.
#[derive(Clone, Serialize, Deserialize)]
pub struct CommandRecord {
    pub command: String,
    pub status: String,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl StepRecord {
    pub fn new(change: &StepChange, state: StepState) -> Self {
        let preview = change.preview.as_ref().map(|preview| PreviewRecord {
            before: preview.before.clone(),
            after: preview.after.clone(),
        });
        Self {
            summary: change.summary.clone(),
            preview,
            state,
            commands: Vec::new(),
        }
    }
}

impl CommandRecord {
    pub fn new(command: &HostCommand, output: &HostCommandOutput) -> Self {
        Self {
            command: command.to_string(),
            status: output.status.to_string(),
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

/// Where a host is in a run.
pub enum HostStatus<'a> {
    Running,
    Waiting,
    Done(&'a HostOutcome),
}

impl HostRecord {
    pub const fn new(name: String) -> Self {
        Self {
            name,
            steps: Vec::new(),
            loose: Vec::new(),
            prints: Vec::new(),
            outcome: None,
            notices: Vec::new(),
        }
    }

    pub fn status(&self) -> HostStatus<'_> {
        match &self.outcome {
            Some(outcome) => HostStatus::Done(outcome),
            None if self.last_state() == Some(StepState::Waiting) => HostStatus::Waiting,
            None => HostStatus::Running,
        }
    }

    /// Start `step`, which takes the commands that previewed it.
    pub fn push_step(&mut self, mut step: StepRecord) {
        step.commands = std::mem::take(&mut self.loose);
        self.steps.push(step);
    }

    /// Keep a command: in the step being applied, or else as a loose one.
    pub fn push_command(&mut self, command: CommandRecord) {
        match self.steps.last_mut() {
            Some(step) if step.state == StepState::Applying => step.commands.push(command),
            Some(_) | None => self.loose.push(command),
        }
    }

    /// Keep a message the job printed, after the steps so far.
    pub fn push_print(&mut self, message: &str) {
        self.prints.push(PrintRecord {
            after_steps: self.steps.len(),
            message: message.to_owned(),
        });
    }

    /// The messages printed after the first `steps` steps and before the next.
    pub fn prints_after(&self, steps: usize) -> impl Iterator<Item = &PrintRecord> {
        self.prints.iter().filter(move |print| print.after_steps == steps)
    }

    pub fn set_last_state(&mut self, state: StepState) {
        if let Some(step) = self.steps.last_mut() {
            step.state = state;
        }
    }

    fn last_state(&self) -> Option<StepState> {
        self.steps.last().map(|step| step.state)
    }

    /// Give steps left half-way an end state, once the run is over.
    pub(super) fn settle(&mut self) {
        for step in &mut self.steps {
            step.state = match step.state {
                StepState::Waiting => StepState::Declined,
                StepState::Applying => StepState::Failed,
                state @ (StepState::Applied { .. } | StepState::Declined | StepState::Failed) => state,
            };
        }
    }
}

//! What a run did on each host, kept as it happens and saved for later.

mod host;
mod store;

use std::fmt::Display;

use dejavu::{HostNotice, JobOutcome, RunReport};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use host::{CommandRecord, HostRecord, HostStatus, PreviewRecord, StepRecord, StepState};
pub use store::{RunStore, SavedRun};

/// One run of a job on its targets.
#[derive(Serialize, Deserialize)]
pub struct RunRecord {
    pub job: String,
    pub started: Timestamp,
    /// `None` while the run goes on.
    pub finished: Option<Timestamp>,
    /// Whether each step waited for approval.
    pub stepping: bool,
    pub hosts: Vec<HostRecord>,
}

/// How a run went on one host.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostOutcome {
    Ok { steps: usize, changed: usize },
    Unreachable { error: String },
    Failed { error: String, steps: usize, changed: usize },
    Stopped { steps: usize, changed: usize },
    /// The tool quit before the run ended.
    Interrupted,
}

/// How many hosts ended each way, and how many steps changed a host.
#[derive(Default)]
pub struct RunTally {
    pub ok: usize,
    pub changed: usize,
    pub unreachable: usize,
    pub failed: usize,
}

impl RunRecord {
    /// A run of `job` that starts now on `hosts`.
    pub fn new(job: &str, hosts: Vec<String>, stepping: bool) -> Self {
        Self {
            job: job.to_owned(),
            started: Timestamp::now(),
            finished: None,
            stepping,
            hosts: hosts.into_iter().map(HostRecord::new).collect(),
        }
    }

    pub const fn is_live(&self) -> bool {
        self.finished.is_none()
    }

    pub fn host_mut(&mut self, name: &str) -> Option<&mut HostRecord> {
        self.hosts.iter_mut().find(|host| host.name == name)
    }

    pub fn all_ok(&self) -> bool {
        self.hosts
            .iter()
            .all(|host| matches!(host.outcome, Some(HostOutcome::Ok { .. })))
    }

    pub fn tally(&self) -> RunTally {
        let mut tally = RunTally::default();
        for host in &self.hosts {
            match &host.outcome {
                Some(HostOutcome::Ok { changed, .. }) => {
                    tally.ok += 1;
                    tally.changed += changed;
                }
                Some(HostOutcome::Failed { changed, .. } | HostOutcome::Stopped { changed, .. }) => {
                    tally.failed += 1;
                    tally.changed += changed;
                }
                Some(HostOutcome::Unreachable { .. }) => tally.unreachable += 1,
                Some(HostOutcome::Interrupted) | None => tally.failed += 1,
            }
        }
        tally
    }

    /// Take each host's outcome and notices from `report`, and end the run.
    pub fn finish<THost: Display>(&mut self, report: &RunReport<THost>) {
        for host_report in &report.hosts {
            let Some(host) = self.host_mut(&host_report.host.to_string()) else {
                continue;
            };
            host.outcome = Some(outcome_record(&host_report.outcome));
            host.notices = host_report.notices.iter().map(notice_text).collect();
        }
        self.end();
    }

    /// End the run before the engine did, as when the tool quits during it.
    pub fn interrupt(&mut self) {
        for host in &mut self.hosts {
            host.outcome.get_or_insert(HostOutcome::Interrupted);
        }
        self.end();
    }

    fn end(&mut self) {
        for host in &mut self.hosts {
            host.settle();
        }
        self.finished = Some(Timestamp::now());
    }
}

fn outcome_record(outcome: &JobOutcome) -> HostOutcome {
    match outcome {
        JobOutcome::Ok { steps, changed } => HostOutcome::Ok {
            steps: *steps,
            changed: *changed,
        },
        JobOutcome::Unreachable(error) => HostOutcome::Unreachable {
            error: format!("{error:#}"),
        },
        JobOutcome::Failed { error, steps, changed } => HostOutcome::Failed {
            error: format!("{error:#}"),
            steps: *steps,
            changed: *changed,
        },
        JobOutcome::Stopped { steps, changed } => HostOutcome::Stopped {
            steps: *steps,
            changed: *changed,
        },
    }
}

fn notice_text(notice: &HostNotice) -> String {
    match notice {
        HostNotice::LearnedHostKey(key) => {
            format!("recorded new host key {} in {}", key.fingerprint, key.known_hosts.display())
        }
        HostNotice::DisconnectFailed(err) => format!("disconnecting failed: {err:#}"),
    }
}

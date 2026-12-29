use crate::ssh::LearnedHostKey;

/// How a run went on one host.
pub enum JobOutcome {
    /// The host could not be connected to, so the job did not run on it.
    Unreachable(anyhow::Error),
    /// The job ran to the end.
    Ok {
        /// How many steps ran.
        steps: usize,
        /// How many of those steps changed the host.
        changed: usize,
    },
    /// The job returned an error on this host, which stopped it on every host.
    Failed {
        /// Why it failed.
        error: anyhow::Error,
        /// How many steps ran before it did.
        steps: usize,
        /// How many of those steps changed the host.
        changed: usize,
    },
    /// The job was stopped on this host by a step hook, or by a failure on
    /// another host.
    Stopped {
        /// How many steps ran before it was stopped.
        steps: usize,
        /// How many of those steps changed the host.
        changed: usize,
    },
}

/// Something about a host worth telling, apart from how the job went.
pub enum HostNotice {
    /// Its host key was new, and was recorded.
    LearnedHostKey(LearnedHostKey),
    /// Disconnecting from it failed.
    DisconnectFailed(anyhow::Error),
}

/// What a run did on one target.
pub struct HostReport<THost> {
    /// The target.
    pub host: THost,
    /// How the run went there.
    pub outcome: JobOutcome,
    /// What else happened there, in order.
    pub notices: Vec<HostNotice>,
}

/// What a run did on every target, in the order the targets were given.
pub struct RunReport<THost> {
    /// Each target and how the run went there.
    pub hosts: Vec<HostReport<THost>>,
}

impl<THost> RunReport<THost> {
    /// Whether the job ran to the end on every target.
    #[must_use]
    pub fn all_ok(&self) -> bool {
        self.hosts
            .iter()
            .all(|report| matches!(report.outcome, JobOutcome::Ok { .. }))
    }
}

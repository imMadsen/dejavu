use std::fmt::Display;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use futures_util::future::join_all;

use crate::context::{RunContext, JobContext, HostRun};
use crate::hooks::Hooks;
use crate::inventory::Inventory;
use crate::job::Job;
use crate::report::{HostNotice, HostReport, JobOutcome, RunReport};
use crate::secret::{mask_command, mask_error, mask_output};
use crate::shared::SharedValues;
use crate::ssh::{SshClient, SshConfig};
use crate::sync::RunControl;

/// Runs jobs on the hosts of an inventory.
pub struct Dejavu<THost, TTag> {
    inventory: Inventory<THost, TTag>,
}

impl<THost, TTag> Dejavu<THost, TTag> {
    /// Run jobs on the hosts of `inventory`.
    #[must_use]
    pub const fn new(inventory: Inventory<THost, TTag>) -> Self {
        Self { inventory }
    }

    /// The inventory jobs run against.
    #[must_use]
    pub const fn inventory(&self) -> &Inventory<THost, TTag> {
        &self.inventory
    }

    /// The inventory, to add overrides to before running.
    #[must_use]
    pub const fn inventory_mut(&mut self) -> &mut Inventory<THost, TTag> {
        &mut self.inventory
    }
}

impl<THost: PartialEq + Display + Clone, TTag: PartialEq> Dejavu<THost, TTag> {
    /// Run `job` on every host of `targets` at once; a host named twice runs
    /// once. A failure on one host stops the job on all of them at their next
    /// step or sync point: a step that has started always finishes.
    pub async fn run(&self, job: &Job<THost, TTag>, targets: &[THost], hooks: &Hooks) -> RunReport<THost> {
        let mut unique: Vec<THost> = Vec::with_capacity(targets.len());
        for host in targets {
            if !unique.contains(host) {
                unique.push(host.clone());
            }
        }
        let connections = join_all(unique.iter().map(|host| {
            let ssh_config = self.inventory.get(host).map(|entry| &entry.ssh_config);
            connect(host, ssh_config)
        }))
        .await;

        let reachable = connections.iter().filter(|connection| connection.is_ok()).count();
        let run = RunContext {
            inventory: &self.inventory,
            targets: &unique,
            hooks,
            control: RunControl::new(reachable),
            shared: SharedValues::default(),
        };
        let hosts = join_all(
            unique
                .iter()
                .zip(connections)
                .map(|(host, connection)| run_on_host(&run, job, host, connection)),
        )
        .await;
        RunReport { hosts }
    }
}

/// Connect to a host. One without an [`SshConfig`] is not in the inventory.
async fn connect<THost: Display>(host: &THost, ssh_config: Option<&SshConfig>) -> Result<SshClient> {
    let ssh_config = ssh_config.with_context(|| format!("{host} is not in the inventory"))?;
    SshClient::connect(ssh_config)
        .await
        .with_context(|| format!("connecting to {host}"))
}

async fn run_on_host<THost: Display + Clone, TTag>(
    run: &RunContext<'_, THost, TTag>,
    job: &Job<THost, TTag>,
    host: &THost,
    connection: Result<SshClient>,
) -> HostReport<THost> {
    let mut client = match connection {
        Ok(client) => client,
        Err(err) => {
            return HostReport {
                host: host.clone(),
                outcome: JobOutcome::Unreachable(err),
                notices: Vec::new(),
            };
        }
    };
    let name = host.to_string();
    let mut notices: Vec<HostNotice> = client
        .learned_host_key()
        .map(|key| HostNotice::LearnedHostKey(key.clone()))
        .into_iter()
        .collect();
    if let Some(hook) = &run.hooks.command {
        let (hook, name) = (Rc::clone(hook), name.clone());
        client.set_observer(Box::new(move |command, output| {
            hook.after_command(&name, &mask_command(command), &mask_output(output));
        }));
    }
    let mut host_run = HostRun {
        name,
        client,
        steps: 0,
        changed: 0,
        stopped: false,
    };

    let result = (job.run)(&mut JobContext {
        run,
        host,
        host_run: &mut host_run,
    })
    .await;
    match &result {
        Ok(()) => run.control.finish(),
        Err(_) => run.control.stop(),
    }

    let (steps, changed) = (host_run.steps, host_run.changed);
    let outcome = match result {
        // Also when the job went on after a step was stopped.
        _ if host_run.stopped => JobOutcome::Stopped { steps, changed },
        Ok(()) => JobOutcome::Ok { steps, changed },
        Err(error) => JobOutcome::Failed { error: mask_error(error), steps, changed },
    };
    if let Err(err) = host_run.client.close().await {
        notices.push(HostNotice::DisconnectFailed(err));
    }
    HostReport {
        host: host.clone(),
        outcome,
        notices,
    }
}

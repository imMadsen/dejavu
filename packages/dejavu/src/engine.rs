use std::rc::Rc;

use anyhow::{Context as _, Result};
use futures_util::future::join_all;

use crate::context::{RunContext, JobContext, HostRun};
use crate::hooks::Hooks;
use crate::inventory::{Inventory, InventoryHost};
use crate::job::Job;
use crate::report::{HostNotice, HostReport, JobOutcome, RunReport};
use crate::secret::{mask_command, mask_error, mask_output};
use crate::shared::SharedValues;
use crate::ssh::SshClient;
use crate::sync::RunControl;

/// Runs jobs on the hosts of an inventory.
pub struct Dejavu {
    inventory: Inventory,
}

impl Dejavu {
    /// Run jobs on the hosts of `inventory`.
    #[must_use]
    pub const fn new(inventory: Inventory) -> Self {
        Self { inventory }
    }

    /// The inventory jobs run against.
    #[must_use]
    pub const fn inventory(&self) -> &Inventory {
        &self.inventory
    }

    /// The inventory, to add overrides to before running.
    #[must_use]
    pub const fn inventory_mut(&mut self) -> &mut Inventory {
        &mut self.inventory
    }

    /// Run `job` on every host named in `targets` at once; a host named twice
    /// runs once. A failure on one host stops the job on all of them at their
    /// next step or sync point: a step that has started always finishes.
    pub async fn run(&self, job: &Job, targets: &[String], hooks: &Hooks) -> RunReport {
        let mut unique: Vec<String> = Vec::with_capacity(targets.len());
        for name in targets {
            if !unique.contains(name) {
                unique.push(name.clone());
            }
        }
        let connections = join_all(unique.iter().map(|name| self.connect(name))).await;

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
                .map(|(name, connection)| run_on_host(&run, job, name, connection)),
        )
        .await;
        RunReport { hosts }
    }

    /// Connect to the host named `name`.
    async fn connect(&self, name: &str) -> Result<(&InventoryHost, SshClient)> {
        let host = self
            .inventory
            .get(name)
            .with_context(|| format!("{name} is not in the inventory"))?;
        let client = SshClient::connect(&host.ssh_config)
            .await
            .with_context(|| format!("connecting to {name}"))?;
        Ok((host, client))
    }
}

async fn run_on_host(
    run: &RunContext<'_>,
    job: &Job,
    name: &str,
    connection: Result<(&InventoryHost, SshClient)>,
) -> HostReport {
    let (host, mut client) = match connection {
        Ok(connected) => connected,
        Err(err) => {
            return HostReport {
                host: name.to_owned(),
                outcome: JobOutcome::Unreachable(err),
                notices: Vec::new(),
            };
        }
    };
    let mut notices: Vec<HostNotice> = client
        .learned_host_key()
        .map(|key| HostNotice::LearnedHostKey(key.clone()))
        .into_iter()
        .collect();
    if let Some(hook) = &run.hooks.command {
        let (hook, name) = (Rc::clone(hook), name.to_owned());
        client.set_observer(Box::new(move |command, output| {
            hook.after_command(&name, &mask_command(command), &mask_output(output));
        }));
    }
    let mut host_run = HostRun {
        name: name.to_owned(),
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
        host: name.to_owned(),
        outcome,
        notices,
    }
}

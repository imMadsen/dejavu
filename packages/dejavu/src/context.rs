use std::any::Any;
use std::fmt::Display;
use std::future::Future;
use std::pin::pin;

use anyhow::{Context as _, Error, Result, anyhow};
use futures_util::future::{Either, select};

use crate::hooks::Hooks;
use crate::inventory::Inventory;
use crate::job::Stopped;
use crate::secret::mask;
use crate::shared::{Shared, SharedValues};
use crate::ssh::{SshClient, SshConfig};
use crate::step::{Step, StepChange, StepPreview, StepVerdict};
use crate::sync::RunControl;
use crate::vars::Vars;

fn mask_preview(preview: StepPreview) -> StepPreview {
    let mask = |text: String| mask(&text).into_owned();
    StepPreview {
        before: preview.before.map(mask),
        after: preview.after.map(mask),
    }
}

/// One host of a run: its connection, and what ran on it.
pub struct HostRun {
    pub(crate) name: String,
    pub(crate) client: SshClient,
    pub(crate) steps: usize,
    pub(crate) changed: usize,
    /// Once set, every later step and sync point fails with [`Stopped`].
    pub(crate) stopped: bool,
}

/// What every host of one run shares.
pub struct RunContext<'run, THost, TTag> {
    pub(crate) inventory: &'run Inventory<THost, TTag>,
    pub(crate) targets: &'run [THost],
    pub(crate) hooks: &'run Hooks,
    pub(crate) control: RunControl,
    pub(crate) shared: SharedValues,
}

/// What a job sees while it runs on one host.
pub struct JobContext<'run, THost, TTag> {
    pub(crate) run: &'run RunContext<'run, THost, TTag>,
    pub(crate) host: &'run THost,
    pub(crate) host_run: &'run mut HostRun,
}

impl<'run, THost, TTag> JobContext<'run, THost, TTag> {
    /// How this host is reached.
    #[must_use]
    pub const fn ssh_config(&self) -> &SshConfig {
        self.host_run.client.config()
    }

    /// The host this job is running on.
    #[must_use]
    pub const fn host(&self) -> &THost {
        self.host
    }

    /// This host's name, as hooks see it.
    #[must_use]
    pub fn host_name(&self) -> &str {
        &self.host_run.name
    }

    /// The whole inventory, including the hosts this run leaves out.
    #[must_use]
    pub const fn inventory(&self) -> &Inventory<THost, TTag> {
        self.run.inventory
    }

    /// The hosts this run was started on.
    #[must_use]
    pub const fn targets(&self) -> &[THost] {
        self.run.targets
    }

    /// The first of the run's [`Hooks::extensions`] of type `TExtension`.
    #[must_use]
    pub fn extension<TExtension: Any>(&self) -> Option<&'run TExtension> {
        let hooks: &'run Hooks = self.run.hooks;
        hooks
            .extensions
            .iter()
            .find_map(|extension| extension.downcast_ref::<TExtension>())
    }

    /// Read or change this run's `TShared`, which every host shares, such as
    /// `ctx.shared(|kernels: &mut Kernels| kernels.push(release))`.
    /// To see what every host added, [`sync`](Self::sync) first.
    ///
    /// # Panics
    ///
    /// If called again from within `update`.
    pub fn shared<TShared, TOutput, TUpdate>(&self, update: TUpdate) -> TOutput
    where
        TShared: Shared,
        TUpdate: FnOnce(&mut TShared) -> TOutput,
    {
        self.run.shared.update(update)
    }

    /// Wait for `future`, such as an answer from the user, unless the run is
    /// stopped first, here or on another host.
    ///
    /// # Errors
    ///
    /// [`Stopped`], with `what` as context, if the run was stopped; or the
    /// error of `future`.
    pub async fn unless_stopped<TOutput, TFuture>(&mut self, what: &str, future: TFuture) -> Result<TOutput>
    where
        TFuture: Future<Output = Result<TOutput>>,
    {
        let control = &self.run.control;
        if self.host_run.stopped || control.is_stopped() {
            return Err(self.stop(what));
        }
        match select(pin!(control.stopped()), pin!(future)).await {
            Either::Left(((), _)) => Err(self.stop(what)),
            Either::Right((result, _)) => result,
        }
    }

    /// Wait until the job on every host still running has reached a sync
    /// point. A host whose job has finished is no longer waited for.
    ///
    /// # Errors
    ///
    /// [`Stopped`] if the run was stopped, here or on another host.
    pub async fn sync(&mut self) -> Result<()> {
        if self.host_run.stopped {
            return Err(anyhow!(Stopped));
        }
        if self.run.control.sync().await.is_err() {
            return Err(self.stop("sync"));
        }
        Ok(())
    }

    /// Run `step` on this host. A [`StepHook`](crate::StepHook) sees it first,
    /// with a preview of the change, and may stop the run.
    ///
    /// # Errors
    ///
    /// [`Stopped`] if the run was stopped, the hook's own error, or the error
    /// of [`Step::preview`] or [`Step::apply`], each with the step's summary
    /// as context.
    pub async fn step<TStep: Step>(&mut self, step: TStep) -> Result<TStep::Output> {
        let summary = mask(&step.summary()).into_owned();
        let run = self.run;
        if self.host_run.stopped || run.control.is_stopped() {
            return Err(self.stop(&summary));
        }
        if let Some(hook) = &run.hooks.step {
            let preview = if step.no_log() {
                None
            } else {
                step.preview(&self.host_run.client)
                    .await
                    .with_context(|| summary.clone())?
                    .map(mask_preview)
            };
            let change = StepChange { summary, preview };
            // Another host may stop the run while this one waits for an answer.
            let verdict = {
                let deciding = pin!(hook.before_step(&self.host_run.name, &change));
                // The stop is polled first, so a host stopped meanwhile shows no prompt.
                match select(pin!(run.control.stopped()), deciding).await {
                    Either::Left(((), _)) => StepVerdict::Stop,
                    Either::Right((verdict, _)) => verdict.with_context(|| change.summary.clone())?,
                }
            };
            if matches!(verdict, StepVerdict::Stop) {
                run.control.stop();
                return Err(self.stop(&change.summary));
            }
            return self.apply(&step, &change.summary).await;
        }
        self.apply(&step, &summary).await
    }

    async fn apply<TStep: Step>(&mut self, step: &TStep, summary: &str) -> Result<TStep::Output> {
        self.host_run.steps += 1;
        let client = &self.host_run.client;
        let outcome = if step.no_log() {
            client.hide_output(true);
            let applied = step.apply(client).await;
            client.hide_output(false);
            applied.ok().context("failed; the details are hidden by no_log")
        } else {
            step.apply(client).await
        };
        let outcome = outcome.with_context(|| summary.to_owned())?;
        if outcome.changed {
            self.host_run.changed += 1;
        }
        if let Some(hook) = &self.run.hooks.step {
            hook.after_step(&self.host_run.name, summary, outcome.changed);
        }
        Ok(outcome.output)
    }

    /// Stop the run on this host for good, and give the error that says so.
    fn stop(&mut self, what: &str) -> Error {
        self.host_run.stopped = true;
        anyhow!(Stopped).context(what.to_owned())
    }
}

impl<THost: PartialEq, TTag: PartialEq> JobContext<'_, THost, TTag> {
    /// The tags of this host.
    #[must_use]
    pub fn tags(&self) -> &[TTag] {
        self.run
            .inventory
            .get(self.host)
            .map_or(&[], |entry| entry.tags.as_slice())
    }

    /// Whether this host has `tag`.
    #[must_use]
    pub fn has_tag(&self, tag: &TTag) -> bool {
        self.tags().contains(tag)
    }
}

impl<THost: PartialEq + Display, TTag: Ord + Display> JobContext<'_, THost, TTag> {
    /// This host's variables, resolved from the inventory's overrides.
    #[must_use]
    pub fn vars<TVars: Vars>(&self) -> TVars {
        TVars::resolve(self.run.inventory, self.host)
    }
}

use anyhow::{Result, bail};
use dejavu::{JobContext, SshClient, Step, StepOutcome, StepPreview};

use crate::status::{UnitStatus, query};
use crate::{ServiceAction, ServiceOutcome, run};

/// What [`service()`] makes of a unit's running state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    /// Running. A running unit is left as it is.
    Started,
    /// Not running.
    Stopped,
    /// Restarted, or started if it was not running. Always a change.
    Restarted,
    /// Told to reload its config, or started if it was not running. Always a
    /// change.
    Reloaded,
    /// Running or not, as it is. Only the [`ServiceOpts`] are applied.
    Any,
}

impl ServiceState {
    /// The word for it in a step's summary.
    const fn name(self) -> Option<&'static str> {
        match self {
            Self::Started => Some("started"),
            Self::Stopped => Some("stopped"),
            Self::Restarted => Some("restarted"),
            Self::Reloaded => Some("reloaded"),
            Self::Any => None,
        }
    }

    /// Whether the unit runs afterwards.
    const fn runs(self) -> bool {
        matches!(self, Self::Started | Self::Restarted | Self::Reloaded)
    }
}

/// What else [`service()`] makes true of a unit. `None` leaves it as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceOpts {
    /// Whether it starts at boot. Units without an `[Install]` section, such
    /// as `static` ones, can be neither and are left as they are.
    pub enabled: Option<bool>,
    /// Whether it is masked, so nothing can start it.
    pub masked: Option<bool>,
    /// Run `systemctl daemon-reload` first if the unit's files changed since
    /// systemd read them, such as after writing a new version of it.
    pub daemon_reload: bool,
}

/// Bring a systemd unit to a [`ServiceState`] and the [`ServiceOpts`],
/// running only the `systemctl` commands that change something.
///
/// Step mode shows the unit's load, active and unit file state before and
/// after.
#[derive(Clone, Debug)]
pub struct ServiceStep {
    /// The unit, such as `nginx` (for `nginx.service`) or `fstrim.timer`.
    pub name: String,
    /// Whether it should be running.
    pub state: ServiceState,
    /// What else should be true of it.
    pub opts: ServiceOpts,
}

impl ServiceStep {
    /// Fail if what was asked for contradicts itself.
    fn check(&self) -> Result<()> {
        if self.opts.masked == Some(true) && (self.state.runs() || self.opts.enabled == Some(true)) {
            bail!("{} cannot be masked and also started or enabled", self.name);
        }
        Ok(())
    }

    /// What must happen before the unit's state can be read reliably:
    /// reloading changed files and unmasking it.
    fn prepare(&self, status: &UnitStatus) -> Vec<ServiceAction> {
        let mut actions = Vec::new();
        if self.opts.daemon_reload && status.needs_reload {
            actions.push(ServiceAction::DaemonReload);
        }
        if self.opts.masked == Some(false) && status.masked() {
            actions.push(ServiceAction::Unmask);
        }
        actions
    }

    /// What must happen after [`Self::prepare`], given the state then, in the
    /// order to run it.
    fn converge(&self, status: &UnitStatus) -> Result<Vec<ServiceAction>> {
        let wants_unit = self.state.runs() || self.opts.enabled == Some(true);
        if status.missing() && wants_unit {
            bail!("there is no unit {}; is the name right, and was systemd reloaded?", self.name);
        }
        if status.masked() && self.opts.masked != Some(false) && wants_unit {
            bail!("{} is masked; set masked to Some(false) to unmask it", self.name);
        }
        let mut actions = Vec::new();
        match self.opts.enabled {
            Some(true) if status.disabled() => actions.push(ServiceAction::Enable),
            Some(false) if status.enabled() => actions.push(ServiceAction::Disable),
            Some(_) | None => {}
        }
        let running = status.running();
        match self.state {
            ServiceState::Started if !running => actions.push(ServiceAction::Start),
            ServiceState::Stopped if !status.stopped() => actions.push(ServiceAction::Stop),
            ServiceState::Restarted => actions.push(ServiceAction::Restart),
            ServiceState::Reloaded if running => actions.push(ServiceAction::Reload),
            ServiceState::Reloaded => actions.push(ServiceAction::Start),
            ServiceState::Started | ServiceState::Stopped | ServiceState::Any => {}
        }
        if self.opts.masked == Some(true) && !status.masked() {
            actions.push(ServiceAction::Mask);
        }
        Ok(actions)
    }

    /// What the unit is expected to look like after the step. After an
    /// unmask the unit file state cannot be known before it is done.
    fn after(&self, status: &UnitStatus) -> UnitStatus {
        let mut after = status.clone();
        after.needs_reload = after.needs_reload && !self.opts.daemon_reload;
        if self.opts.masked == Some(false) && status.masked() {
            "loaded".clone_into(&mut after.load);
            "(unmasked)".clone_into(&mut after.file);
        }
        match self.opts.enabled {
            Some(true) if after.disabled() || after.file == "(unmasked)" => "enabled".clone_into(&mut after.file),
            Some(false) if after.enabled() || after.file == "(unmasked)" => "disabled".clone_into(&mut after.file),
            Some(_) | None => {}
        }
        if self.state.runs() {
            "active".clone_into(&mut after.active);
        } else if self.state == ServiceState::Stopped && !after.stopped() {
            "inactive".clone_into(&mut after.active);
        }
        if self.opts.masked == Some(true) {
            "masked".clone_into(&mut after.load);
            "masked".clone_into(&mut after.file);
        }
        after
    }
}

impl Step for ServiceStep {
    type Output = ServiceOutcome;

    fn summary(&self) -> String {
        let flag = |value: Option<bool>, yes: &'static str, no: &'static str| value.map(|on| if on { yes } else { no });
        let parts: Vec<&str> = [
            self.opts.daemon_reload.then_some("daemon-reload"),
            flag(self.opts.masked, "masked", "unmasked"),
            flag(self.opts.enabled, "enabled", "disabled"),
            self.state.name(),
        ]
        .into_iter()
        .flatten()
        .collect();
        if parts.is_empty() {
            return format!("systemd {}", self.name);
        }
        format!("systemd {} ({})", self.name, parts.join(", "))
    }

    async fn preview(&self, client: &SshClient) -> Result<Option<StepPreview>> {
        self.check()?;
        let status = query(client, &self.name).await?;
        Ok(Some(StepPreview {
            before: Some(status.lines()),
            after: Some(self.after(&status).lines()),
        }))
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<ServiceOutcome>> {
        self.check()?;
        let mut status = query(client, &self.name).await?;
        let mut actions = self.prepare(&status);
        if !actions.is_empty() {
            for &action in &actions {
                run(client, action, &self.name).await?;
            }
            status = query(client, &self.name).await?;
        }
        for action in self.converge(&status)? {
            run(client, action, &self.name).await?;
            actions.push(action);
        }
        let changed = !actions.is_empty();
        Ok(StepOutcome {
            output: ServiceOutcome { actions },
            changed,
        })
    }
}

/// Make the unit `name` on the job's host what `state` and `opts` say. Only
/// the `systemctl` commands that change something are run.
///
/// # Errors
///
/// If the name is not a unit name, the request contradicts itself (such as
/// masked and started), the SSH connection fails, the unit is missing or
/// masked and should run, or `systemctl` fails.
pub async fn service<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    name: &str,
    state: ServiceState,
    opts: ServiceOpts,
) -> Result<ServiceOutcome> {
    ctx
        .step(ServiceStep {
            name: name.to_owned(),
            state,
            opts,
        })
        .await
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

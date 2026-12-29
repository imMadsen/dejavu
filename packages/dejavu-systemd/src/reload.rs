use anyhow::Result;
use dejavu::{HostCommand, JobContext, SshClient, Step, StepOutcome};

use crate::{ServiceAction, exec_checked, run};

/// When [`daemon_reload`] reloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DaemonReload {
    /// Only if the files of a loaded unit changed since systemd read them,
    /// such as after writing a unit file or drop-in.
    IfNeeded,
    /// On every run, for changes systemd cannot tell of itself, such as to
    /// `/etc/fstab` or another generator's input. Always a change.
    Always,
}

/// Make systemd read its unit files again, with `systemctl daemon-reload`.
#[derive(Clone, Debug)]
pub struct DaemonReloadStep {
    /// When to reload.
    pub when: DaemonReload,
}

/// Whether any unit in `systemctl show -p NeedDaemonReload`'s output needs a
/// reload.
fn any_needs_reload(output: &str) -> bool {
    output.lines().any(|line| line.trim() == "NeedDaemonReload=yes")
}

impl DaemonReloadStep {
    /// Whether systemd should reload now.
    async fn needed(&self, client: &SshClient) -> Result<bool> {
        if self.when == DaemonReload::Always {
            return Ok(true);
        }
        let command = HostCommand::new("systemctl")
            .arg("show")
            .arg("-p")
            .arg("NeedDaemonReload")
            .arg("--")
            .arg("*");
        let output = exec_checked(client, &command, "checking which units changed").await?;
        Ok(any_needs_reload(&output))
    }
}

impl Step for DaemonReloadStep {
    type Output = bool;

    fn summary(&self) -> String {
        match self.when {
            DaemonReload::IfNeeded => "systemd daemon-reload (if needed)".to_owned(),
            DaemonReload::Always => "systemd daemon-reload".to_owned(),
        }
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<bool>> {
        let changed = self.needed(client).await?;
        if changed {
            run(client, ServiceAction::DaemonReload, "").await?;
        }
        Ok(StepOutcome {
            output: changed,
            changed,
        })
    }
}

/// Make systemd on the job's host read its unit files again. Returns whether
/// it did.
///
/// [`service()`](crate::service()) can do the same for one unit with
/// [`ServiceOpts::daemon_reload`](crate::ServiceOpts::daemon_reload).
///
/// # Errors
///
/// If the SSH connection fails or `systemctl` fails.
pub async fn daemon_reload<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, when: DaemonReload) -> Result<bool> {
    ctx.step(DaemonReloadStep { when }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_whether_any_unit_changed() {
        assert!(any_needs_reload("NeedDaemonReload=no\n\nNeedDaemonReload=yes\n"));
        assert!(!any_needs_reload("NeedDaemonReload=no\n\nNeedDaemonReload=no\n"));
        assert!(!any_needs_reload(""));
    }
}

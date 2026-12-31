//! Steps for jobs that manage systemd units, in the style of `dejavu-std`.
//!
//! Each one reads the unit's state first and runs only the `systemctl`
//! commands that change something, so running a job again reports no
//! changes. In step mode, each shows the unit's state before and after.
//!
//! ```ignore
//! let on = ServiceOpts { at_boot: AtBoot::Enabled, ..ServiceOpts::default() };
//! service(ctx, "nginx", ServiceState::Started, on).await?;
//! service(ctx, "nginx", ServiceState::Reloaded, ServiceOpts::default()).await?;
//! let off = ServiceOpts { at_boot: AtBoot::Disabled, mask: Mask::Masked, ..ServiceOpts::default() };
//! service(ctx, "telnet.socket", ServiceState::Stopped, off).await?;
//!
//! // After writing a unit file, such as with dejavu-std's `copy`:
//! daemon_reload(ctx, DaemonReload::IfNeeded).await?;
//! service(ctx, "app", ServiceState::Started, on).await?;
//! ```
//!
//! To restart a unit only when its config changed, look at what wrote it:
//!
//! ```ignore
//! let config = include_bytes!("../files/nginx.conf");
//! if copy(ctx, config, "/etc/nginx/nginx.conf", FileOpts::default()).await?.changed() {
//!     service(ctx, "nginx", ServiceState::Restarted, ServiceOpts::default()).await?;
//! }
//! ```
//!
//! The steps run `systemctl` as the login user against the system manager,
//! so log in as root.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

mod reload;
mod service;
mod status;

pub use reload::{DaemonReload, DaemonReloadStep, daemon_reload};
pub use service::{AtBoot, Mask, ServiceOpts, ServiceState, ServiceStep, service};

use anyhow::{Context as _, Result, ensure};
use dejavu::{HostCommand, SshClient};

/// One `systemctl` command a step ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    /// `systemctl daemon-reload`: read the unit files again.
    DaemonReload,
    /// `systemctl unmask`.
    Unmask,
    /// `systemctl enable`: start it at boot.
    Enable,
    /// `systemctl disable`: no longer start it at boot.
    Disable,
    /// `systemctl start`.
    Start,
    /// `systemctl stop`.
    Stop,
    /// `systemctl restart`.
    Restart,
    /// `systemctl reload`: have it read its config again.
    Reload,
    /// `systemctl mask`: keep anything from starting it.
    Mask,
}

impl ServiceAction {
    /// The `systemctl` command for it.
    #[must_use]
    pub const fn verb(self) -> &'static str {
        match self {
            Self::DaemonReload => "daemon-reload",
            Self::Unmask => "unmask",
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Reload => "reload",
            Self::Mask => "mask",
        }
    }
}

/// What [`service()`] changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceOutcome {
    /// The `systemctl` commands that were run, in order. Empty if the unit
    /// was already as asked.
    pub actions: Vec<ServiceAction>,
}

impl ServiceOutcome {
    /// Whether the host was changed.
    #[must_use]
    pub const fn changed(&self) -> bool {
        !self.actions.is_empty()
    }
}

/// Run `systemctl` for `action` on the unit `name`. `daemon-reload` takes no
/// unit, so `name` is ignored for it.
///
/// # Errors
///
/// If the SSH connection fails or `systemctl` fails.
async fn run(client: &SshClient, action: ServiceAction, name: &str) -> Result<()> {
    let mut command = HostCommand::new("systemctl").arg(action.verb());
    let mut what = format!("systemctl {}", action.verb());
    if action != ServiceAction::DaemonReload {
        command = command.arg("--").arg(name);
        what = what + " " + name;
    }
    exec_checked(client, &command, &what).await?;
    Ok(())
}

/// Run a command, and fail with its stderr if it does not exit with status 0.
///
/// # Errors
///
/// If the SSH connection fails or the command exits with another status.
async fn exec_checked(client: &SshClient, command: &HostCommand, what: &str) -> Result<String> {
    let output = client
        .exec(command)
        .await
        .with_context(|| format!("running {command} over SSH"))?;
    ensure!(
        output.status.success(),
        "{what} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

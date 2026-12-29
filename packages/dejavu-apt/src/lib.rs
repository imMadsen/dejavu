//! Steps for jobs that manage Debian packages with apt, in the style of
//! `dejavu-std`.
//!
//! Each one compares the host with what was asked for first and changes only
//! what differs, so running a job again reports no changes. In step mode, each
//! shows the packages and their versions before and after.
//!
//! ```ignore
//! apt_update(ctx, AptUpdateOpts::default()).await?;
//! apt(ctx, &["nginx", "curl"], PackageState::Present, AptOpts::default()).await?;
//! apt(ctx, &["openssl"], PackageState::Latest, AptOpts::default()).await?;
//! apt(ctx, &["telnet"], PackageState::Purged, AptOpts::default()).await?;
//! let upgraded = apt_upgrade(ctx, Upgrade::Safe).await?;
//! if upgraded.changed() {
//!     // Restart what needs it.
//! }
//! ```
//!
//! The steps run `apt-get` and `dpkg-query` as the login user, so log in as
//! root. They never ask questions: `DEBIAN_FRONTEND=noninteractive` is set,
//! changed config files keep the host's version, and they wait up to two
//! minutes for another apt, such as unattended-upgrades, to finish.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

mod packages;
mod update;
mod upgrade;

pub use packages::{AptOpts, AptStep, PackageState, apt};
pub use update::{AptUpdateOpts, AptUpdateStep, apt_update};
pub use upgrade::{AptUpgradeStep, Upgrade, apt_upgrade};

use anyhow::{Context as _, Result, ensure};
use dejavu::{HostCommand, HostCommandOutput, SshClient};

/// What an apt step changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AptOutcome {
    /// The packages that were installed, upgraded or removed, in the order
    /// apt was given them. Empty if the host was already as asked.
    pub packages: Vec<String>,
}

impl AptOutcome {
    /// Whether the host was changed.
    #[must_use]
    pub const fn changed(&self) -> bool {
        !self.packages.is_empty()
    }
}

/// `apt-get` with the options every step uses: no questions, keep the host's
/// config files, and wait for another apt to finish.
fn apt_get() -> HostCommand {
    HostCommand::new("env")
        .arg("DEBIAN_FRONTEND=noninteractive")
        .arg("apt-get")
        .arg("-y")
        .arg("-q")
        .arg("-o")
        .arg("DPkg::Lock::Timeout=120")
        .arg("-o")
        .arg("Dpkg::Options::=--force-confdef")
        .arg("-o")
        .arg("Dpkg::Options::=--force-confold")
}

/// Run a command and return its output, whatever its exit status.
///
/// # Errors
///
/// If the SSH connection fails, for example because the host went away.
async fn exec(client: &SshClient, command: &HostCommand) -> Result<HostCommandOutput> {
    client
        .exec(command)
        .await
        .with_context(|| format!("running {command} over SSH"))
}

/// Run a command, and fail with its stderr if it does not exit with status 0.
///
/// # Errors
///
/// If the SSH connection fails or the command exits with another status.
async fn exec_checked(client: &SshClient, command: &HostCommand, what: &str) -> Result<String> {
    let output = exec(client, command).await?;
    ensure!(
        output.status.success(),
        "{what} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

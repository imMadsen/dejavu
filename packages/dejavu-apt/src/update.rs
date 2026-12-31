use std::time::Duration;

use anyhow::{Context as _, Result};
use dejavu::{HostCommand, JobContext, SshClient, Step, StepOutcome};

use crate::{apt_get, exec_checked};

/// When this was last touched is when the lists were last updated. Debian's
/// own periodic updates use the same file.
const STAMP: &str = "/var/lib/apt/periodic/update-success-stamp";

/// When [`apt_update`] updates the package lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AptUpdateOpts {
    /// Update only if the last one was at least this long ago. Zero, the
    /// default, updates on every run.
    pub if_older_than: Duration,
}

/// Update the package lists with `apt-get update`. It counts as a change only
/// if the lists changed, so a run against an unchanged mirror reports none.
#[derive(Clone, Debug)]
pub struct AptUpdateStep {
    /// When to update.
    pub opts: AptUpdateOpts,
}

/// `90s`, `5m` or `2h`: the largest whole unit.
fn short(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs != 0 && secs.is_multiple_of(3600) {
        format!("{}h", secs / 3600)
    } else if secs != 0 && secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

/// How long ago the lists were last updated, given `stat`'s mtime of the
/// stamp (empty if there is none) and the host's time, in seconds. `None` if
/// they never were.
fn age(stamp: &str, now: &str) -> Result<Option<Duration>> {
    let stamp = stamp.trim();
    if stamp.is_empty() {
        return Ok(None);
    }
    let stamp: u64 = stamp.parse().with_context(|| format!("stat gave the time {stamp:?}"))?;
    let now: u64 = now.trim().parse().with_context(|| format!("date gave the time {now:?}"))?;
    Ok(Some(Duration::from_secs(now.saturating_sub(stamp))))
}

/// The name, size and time of each package list, one a line, to tell whether
/// an update changed any.
async fn fingerprint(client: &SshClient) -> Result<String> {
    let command = HostCommand::shell(
        "find /var/lib/apt/lists -maxdepth 1 -type f ! -name lock -printf '%f %s %T@\\n' | sort",
    );
    exec_checked(client, &command, "listing the package lists").await
}

impl AptUpdateStep {
    /// Whether the last update is recent enough to skip this one.
    async fn fresh(&self, client: &SshClient) -> Result<bool> {
        if self.opts.if_older_than.is_zero() {
            return Ok(false);
        }
        let command = HostCommand::shell(&format!("stat -c %Y {STAMP} 2>/dev/null; echo; date +%s"));
        let output = exec_checked(client, &command, "reading when apt last updated").await?;
        let (stamp, now) = output.split_once("\n\n").unwrap_or(("", output.as_str()));
        Ok(age(stamp, now)?.is_some_and(|age| age < self.opts.if_older_than))
    }
}

impl Step for AptUpdateStep {
    type Output = bool;

    fn summary(&self) -> String {
        if self.opts.if_older_than.is_zero() {
            "apt update".to_owned()
        } else {
            format!("apt update (if older than {})", short(self.opts.if_older_than))
        }
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<bool>> {
        if self.fresh(client).await? {
            return Ok(StepOutcome {
                output: false,
                changed: false,
            });
        }
        let before = fingerprint(client).await?;
        exec_checked(client, &apt_get().arg("update"), "apt-get update").await?;
        let stamp = HostCommand::shell(&format!("mkdir -p /var/lib/apt/periodic && touch {STAMP}"));
        exec_checked(client, &stamp, "marking the update time").await?;
        let changed = fingerprint(client).await? != before;
        Ok(StepOutcome {
            output: changed,
            changed,
        })
    }
}

/// Update the package lists on the job's host, unless
/// [`AptUpdateOpts::if_older_than`] says they are recent enough. Gives whether the
/// lists changed.
///
/// # Errors
///
/// If the SSH connection fails or `apt-get update` fails, for example
/// because a repository cannot be reached.
pub async fn apt_update(
    ctx: &mut JobContext<'_>,
    opts: AptUpdateOpts,
) -> Result<bool> {
    ctx.step(AptUpdateStep { opts }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_durations() {
        assert_eq!(short(Duration::from_secs(7200)), "2h");
        assert_eq!(short(Duration::from_secs(300)), "5m");
        assert_eq!(short(Duration::from_secs(90)), "90s");
        assert_eq!(short(Duration::ZERO), "0s");
    }

    #[test]
    fn reads_the_age() {
        assert_eq!(age("100\n", "160\n").unwrap(), Some(Duration::from_secs(60)));
        assert_eq!(age("", "160\n").unwrap(), None);
        assert_eq!(age("200", "160").unwrap(), Some(Duration::ZERO));
        age("soon", "160").unwrap_err();
    }
}

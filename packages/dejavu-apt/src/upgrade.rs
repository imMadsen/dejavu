use anyhow::Result;
use dejavu::{JobContext, SshClient, Step, StepOutcome, StepPreview};

use crate::{AptOutcome, apt_get, exec_checked};

/// Which packages [`apt_upgrade`] may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upgrade {
    /// `apt-get upgrade`: upgrade installed packages, but never install new
    /// ones or remove any. Upgrades that need either are held back.
    Safe,
    /// `apt-get dist-upgrade`: upgrade everything, installing or removing
    /// packages where an upgrade needs it.
    Full,
}

impl Upgrade {
    /// The `apt-get` command for it.
    const fn action(self) -> &'static str {
        match self {
            Self::Safe => "upgrade",
            Self::Full => "dist-upgrade",
        }
    }
}

/// Upgrade the installed packages to the newest versions the package lists
/// offer. Run [`apt_update`](crate::apt_update) first to learn of them.
///
/// It asks apt what it would do first, so it counts as a change only if
/// there is something to upgrade, and step mode shows each package's version
/// before and after.
#[derive(Clone, Debug)]
pub struct AptUpgradeStep {
    /// How far to go.
    pub upgrade: Upgrade,
}

/// One package an upgrade changes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    /// The package name.
    name: String,
    /// The installed version, if it is installed.
    old: Option<String>,
    /// The version after the upgrade, if it is not removed.
    new: Option<String>,
}

/// Read what `apt-get -s` would do: `Inst name [old] (new ...)` for an
/// install or upgrade, `Remv name [old]` for a removal. Other lines, such as
/// `Conf`, say nothing new.
fn parse_simulation(output: &str) -> Vec<Change> {
    output
        .lines()
        .filter_map(|line| {
            let (removes, rest) = if let Some(rest) = line.strip_prefix("Inst ") {
                (false, rest)
            } else {
                (true, line.strip_prefix("Remv ")?)
            };
            let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let old = rest
                .strip_prefix('[')
                .and_then(|rest| rest.split_once(']'))
                .map(|(old, _)| old.to_owned());
            let new = (!removes)
                .then(|| rest.split_once('(')?.1.split([' ', ')']).next().map(str::to_owned))
                .flatten();
            Some(Change {
                name: name.to_owned(),
                old,
                new,
            })
        })
        .collect()
}

impl AptUpgradeStep {
    /// What the upgrade would change, by asking apt.
    async fn plan(&self, client: &SshClient) -> Result<Vec<Change>> {
        let action = self.upgrade.action();
        let command = apt_get().arg("-s").arg(action);
        let output = exec_checked(client, &command, &format!("simulating apt-get {action}")).await?;
        Ok(parse_simulation(&output))
    }
}

impl Step for AptUpgradeStep {
    type Output = AptOutcome;

    fn summary(&self) -> String {
        format!("apt {}", self.upgrade.action())
    }

    async fn preview(&self, client: &SshClient) -> Result<Option<StepPreview>> {
        let changes = self.plan(client).await?;
        let version = |name: &str, version: Option<&String>, missing: &str| {
            format!("{name} {}\n", version.map_or(missing, String::as_str))
        };
        Ok(Some(StepPreview {
            before: Some(
                changes
                    .iter()
                    .map(|change| version(&change.name, change.old.as_ref(), "(not installed)"))
                    .collect(),
            ),
            after: Some(
                changes
                    .iter()
                    .map(|change| version(&change.name, change.new.as_ref(), "(removed)"))
                    .collect(),
            ),
        }))
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<AptOutcome>> {
        let changes = self.plan(client).await?;
        if changes.is_empty() {
            return Ok(StepOutcome {
                output: AptOutcome::default(),
                changed: false,
            });
        }
        let action = self.upgrade.action();
        exec_checked(client, &apt_get().arg(action), &format!("apt-get {action}")).await?;
        Ok(StepOutcome {
            output: AptOutcome {
                packages: changes.into_iter().map(|change| change.name).collect(),
            },
            changed: true,
        })
    }
}

/// Upgrade the packages on the job's host, as far as `upgrade` allows. Gives
/// the packages that changed.
///
/// # Errors
///
/// If the SSH connection fails or `apt-get` fails.
pub async fn apt_upgrade<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    upgrade: Upgrade,
) -> Result<AptOutcome> {
    ctx.step(AptUpgradeStep { upgrade }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_simulation() {
        let output = "\
Reading package lists...
The following packages will be upgraded:
  libssl3t64 openssl
Inst libssl3t64 [3.5.1-1] (3.5.4-1~deb13u1 Debian-Security:13/stable-security [amd64])
Inst newdep (2.0-1 Debian:13.2/stable [amd64])
Remv olddep [1.0-1]
Conf libssl3t64 (3.5.4-1~deb13u1 Debian-Security:13/stable-security [amd64])
";
        assert_eq!(parse_simulation(output), vec![
            Change {
                name: "libssl3t64".to_owned(),
                old: Some("3.5.1-1".to_owned()),
                new: Some("3.5.4-1~deb13u1".to_owned()),
            },
            Change {
                name: "newdep".to_owned(),
                old: None,
                new: Some("2.0-1".to_owned()),
            },
            Change {
                name: "olddep".to_owned(),
                old: Some("1.0-1".to_owned()),
                new: None,
            },
        ]);
    }

    #[test]
    fn reads_nothing_to_do() {
        assert_eq!(parse_simulation("Reading package lists...\n0 upgraded, 0 newly installed.\n"), Vec::new());
    }
}

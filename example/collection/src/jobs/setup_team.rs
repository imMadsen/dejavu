//! The job that sets up a team on a host.

use anyhow::Result;
use dejavu::{Config, JobContext};
use dejavu_std::{FileOpts, Template, template};

use crate::steps::{UserOpts, group, user};

/// The team a host gets. Override it in your inventory, or with
/// `-e TeamConfig.members=ana,bo` on the command line.
#[derive(Debug, Config)]
pub struct TeamConfig {
    /// The team's group.
    pub team: String,
    /// The members' user names.
    pub members: Vec<String>,
    /// The members' login shell.
    pub shell: String,
}

impl Default for TeamConfig {
    fn default() -> Self {
        Self {
            team: "team".into(),
            members: Vec::new(),
            shell: "/bin/bash".into(),
        }
    }
}

const TARGET_PROFILE: &str = "/etc/profile.d/dejavu-team.sh";

/// Creates the team's group and an account for each member in it, and greets
/// members when they log in. Members who leave the config keep their account.
///
/// # Errors
///
/// If a step fails.
pub async fn setup_team(ctx: &mut JobContext<'_>, config: TeamConfig) -> Result<()> {
    group(ctx, &config.team).await?;
    for member in &config.members {
        let opts = UserOpts {
            shell: config.shell.clone(),
            groups: vec![config.team.clone()],
        };
        user(ctx, member, opts).await?;
    }
    let greeting = Template::new(include_str!("../../templates/team.sh"))
        .set("team", &config.team)
        .set("members", config.members.join(", "));
    let readable = FileOpts {
        mode: 0o644,
        ..FileOpts::default()
    };
    template(ctx, greeting, TARGET_PROFILE, readable).await?;
    Ok(())
}

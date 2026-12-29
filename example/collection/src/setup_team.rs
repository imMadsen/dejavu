//! The job that sets up a team on a host.

use anyhow::Result;
use dejavu_std::{FileOpts, template, vars};

use crate::account::{UserOpts, group, user};

dejavu::config! {
    /// The team a host gets. Override it in your inventory, or with
    /// `-e TeamConfig.members=ana,bo` on the command line.
    #[derive(Debug)]
    pub struct TeamConfig {
        /// The team's group.
        pub team: String,
        /// The members' user names.
        pub members: Vec<String>,
        /// The members' login shell.
        pub shell: String,
    }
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
pub async fn setup_team<THost, TTag>(ctx: &mut dejavu::JobContext<'_, THost, TTag>, config: TeamConfig) -> Result<()> {
    group(ctx, &config.team).await?;
    for member in &config.members {
        let opts = UserOpts {
            shell: config.shell.clone(),
            groups: vec![config.team.clone()],
        };
        user(ctx, member, opts).await?;
    }
    let vars = vars! { team = config.team, members = config.members.join(", ") };
    let readable = FileOpts {
        mode: Some(0o644),
        ..FileOpts::default()
    };
    template!(ctx, "templates/team.sh", TARGET_PROFILE, &vars, readable).await?;
    Ok(())
}

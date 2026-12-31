//! Example job that runs other jobs: sshd, the message of the day, and the
//! team from the dejavu-team collection.
//!
//! It takes the configs of all three and passes each one on.

use anyhow::Result;
use dejavu::JobContext;
use dejavu_team::TeamConfig;
use dejavu_team::jobs::setup_team;

use super::update_motd::{MotdConfig, update_motd};
use super::update_sshd::{SshdConfig, update_sshd};

pub async fn update_host(
    ctx: &mut JobContext<'_>,
    (sshd, motd, team): (SshdConfig, MotdConfig, TeamConfig),
) -> Result<()> {
    update_sshd(ctx, sshd).await?;
    update_motd(ctx, motd).await?;
    setup_team(ctx, team).await
}

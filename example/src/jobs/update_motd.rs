//! Example job that writes the message of the day.

use anyhow::Result;
use dejavu_std::{FileOpts, debug, prompt, select, template, vars};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::JobContext;

dejavu::config! {
    /// The variables of this job. Override them in the inventory, or with
    /// `-e MotdConfig.owner=Rasmus` on the command line.
    #[derive(Debug, Default)]
    pub struct MotdConfig {
        /// An extra line under the greeting; none when empty.
        pub environment: String,
        pub server_type: String,
        /// Asked for once per run where no override sets it.
        pub owner: Option<String>,
        /// Asked for once per run where no override sets it.
        pub status: Option<String>,
    }
}

const TARGET_MOTD: &str = "/etc/motd";

pub async fn update_motd(ctx: &mut JobContext<'_>, config: MotdConfig) -> Result<()> {
    // This host's tags, and every host in the inventory with its tags.
    let tags = ctx.tags().iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    let fleet = ctx
        .inventory()
        .hosts()
        .iter()
        .map(|entry| {
            let tags = entry.tags.iter().map(ToString::to_string).collect::<Vec<_>>();
            format!("  {} [{}]", entry.host, tags.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n");
    // The time of this run, so the file changes on every run.
    let updated_at = Timestamp::now().to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M %Z").to_string();
    // Asked once per run, unless set like `-e MotdConfig.owner=Rasmus`.
    let owner = prompt(ctx, "Who looks after these hosts?", |c: &MotdConfig| &c.owner).await?;
    let options = ["live", "maintenance"];
    let status = select(ctx, "What state are these hosts in?", &options, |c: &MotdConfig| &c.status).await?;

    debug(ctx, &format!("motd by {owner}, hosts {status}"));

    let vars = vars! {
        host = ctx.ssh_config().host,
        environment = config.environment,
        server_type = config.server_type,
        tags,
        fleet,
        updated_at,
        owner,
        status,
    };
    template!(ctx, "templates/motd", TARGET_MOTD, &vars, FileOpts::default()).await?;
    Ok(())
}

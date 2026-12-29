//! The command line arguments.

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "Run jobs on hosts over SSH. Without a command, opens the interactive view")]
pub struct Args {
    /// Set a field of a config on every host, over the inventory's
    /// overrides, such as MotdConfig.owner=Ana. A job does not ask for a field
    /// that is set. Repeat it for several.
    #[arg(short = 'e', long = "set", global = true, value_name = "CONFIG.FIELD=VALUE", value_parser = parse_setting)]
    pub settings: Vec<Setting>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// List the hosts of the inventory, with their address and tags
    ListHosts,

    /// List the jobs, with the configs they read
    ListJobs,

    /// List the saved runs, newest first
    ListRuns,

    /// Show how each config of a job resolves on each host
    ShowConfig {
        /// The job, as list-jobs shows it
        job_name: String,

        /// Only these hosts, or the hosts with these tags
        #[arg(short, long, value_delimiter = ',', value_name = "HOST|TAG")]
        limit: Vec<String>,
    },

    /// Run a job on every host, or only on some with --limit. Opens the
    /// interactive view unless --plain is given or there is no terminal.
    /// Every run is saved, to open later with `load`.
    Job {
        /// The job to run, as list-jobs shows it
        job_name: String,

        /// Run only on these hosts, or the hosts with these tags. Repeat it or
        /// separate names with commas. Syncing then waits only for these hosts.
        #[arg(short, long, value_delimiter = ',', value_name = "HOST|TAG")]
        limit: Vec<String>,

        /// Wait for approval before applying each step
        #[arg(short, long)]
        step: bool,

        /// Print the run as it goes and exit, instead of opening the view
        #[arg(short, long)]
        plain: bool,

        /// With plain output: also show every command each step runs, with its
        /// status and output
        #[arg(short, long)]
        verbose: bool,
    },

    /// Open a saved run: the newest, the newest of a job, or one by its id
    Load {
        /// A job name, or the start of a run id, as list-runs shows it
        run: Option<String>,

        /// Print the run instead of opening the view
        #[arg(short, long)]
        plain: bool,

        /// With plain output: only these hosts
        #[arg(long, value_delimiter = ',', value_name = "HOST")]
        host: Vec<String>,

        /// With plain output: also show every command each step ran, with its
        /// status and output
        #[arg(short, long)]
        verbose: bool,
    },
}

/// A config field set with `-e`.
#[derive(Clone)]
pub struct Setting {
    pub config: String,
    pub field: String,
    pub value: String,
}

fn parse_setting(text: &str) -> Result<Setting, String> {
    let (name, value) = text
        .split_once('=')
        .ok_or_else(|| format!("{text:?} is not CONFIG.FIELD=VALUE"))?;
    let (config, field) = name
        .split_once('.')
        .ok_or_else(|| format!("{name:?} is not CONFIG.FIELD, such as MotdConfig.owner"))?;
    Ok(Setting {
        config: config.to_owned(),
        field: field.to_owned(),
        value: value.to_owned(),
    })
}

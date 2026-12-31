//! A command line tool over the test hosts. `cargo run` opens the interactive
//! view; `cargo run -- job update_sshd --step` steps through a job in it, and
//! `cargo run -- job update_sshd --plain` runs it without. See `--help`.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]
#![expect(missing_docs, reason = "an example binary, not a library")]

mod jobs;
use std::path::PathBuf;

use anyhow::Result;
use dejavu::{Global, Inventory, SshConfig, Tag};
use dejavu_cli::DejavuCli;
use dejavu_team::TeamConfig;

use jobs::get_kernels::get_kernels;
use jobs::update_host::update_host;
use jobs::update_motd::{MotdConfig, update_motd};
use jobs::update_sshd::update_sshd;

/// A local test host on `port`, as started by `compose.yaml`.
fn test_host(port: u16) -> SshConfig {
    SshConfig {
        host: "127.0.0.1".into(),
        port,
        user: "root".into(),
        // Relative to the directory you run from: this example directory.
        // The key is a committed test key; use your own for real hosts.
        private_key: PathBuf::from("test-host/test_key"),
        known_hosts: PathBuf::from(".dejavu/known_hosts"),
        // Trust the test host on first use; a changed key is still rejected.
        accept_new_host_key: true,
    }
}

// The tags. Each is a type, listed with `.tag(...)` below. Every inventory
// also has `dejavu::Global`, `Local` and `Remote`.
pub struct Development;
impl Tag for Development {}

pub struct Production;
impl Tag for Production {}

pub struct Application;
impl Tag for Application {}

pub struct Database;
impl Tag for Database {}

dejavu::hosts! {
    // Every host is tagged `Global` as well, and `Local` if it is named
    // `Localhost`, or `Remote` if not.
    pub enum Host {
        // This machine, reached over SSH as you, with your own key. Needs an
        // SSH server running here that accepts that key. Uncomment to run jobs
        // here too.
        // Localhost => SshConfig {
        //     host: "127.0.0.1".into(),
        //     port: 22,
        //     user: std::env::var("USER").unwrap_or_default(),
        //     private_key: PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".ssh/id_ed25519"),
        //     known_hosts: PathBuf::from(".dejavu/known_hosts"),
        //     accept_new_host_key: true,
        // }, [/* Tagging localhost is considered bad practice. */],

        // Development
        DevelopmentApplication => test_host(2222), [Development, Application],
        DevelopmentDatabase => test_host(2223), [Development, Database],

        // Production
        ProductionApplication => test_host(2224), [Production, Application],
        ProductionDatabase => test_host(2225), [Production, Database],
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let inventory = Inventory::new(Host::all())
        // Tags: overrides of later ones win over earlier ones
        .tag(Development)
        .tag(Production)
        .tag(Application)
        .tag(Database)
        // Overrides: server type
        .override_config(Global, |c: &mut MotdConfig| c.server_type = "Unknown".into())
        .override_config(Database, |c: &mut MotdConfig| c.server_type = "Database".into())
        .override_config(Application, |c: &mut MotdConfig| c.server_type = "Application".into())
        // Overrides: environment
        .override_config(Development, |c: &mut MotdConfig| c.environment = "DEVELOPMENT: go nuts".into())
        .override_config(Production, |c: &mut MotdConfig| c.environment = "PRODUCTION: be careful".into())
        // Overrides: the team, from the dejavu-team collection
        .override_config(Global, |c: &mut TeamConfig| {
            c.team = "ops".into();
            c.members = vec!["ana".into(), "bo".into()];
        })
        .override_config(Development, |c: &mut TeamConfig| c.members.push("intern".into()))
        // Jobs
        .job("update_sshd", update_sshd)
        .job("update_motd", update_motd)
        .job("update_host", update_host)
        .job("get_kernels", get_kernels)
        // A collection's job is added like your own, under any name.
        .job("setup_team", dejavu_team::jobs::setup_team);

    DejavuCli::new(inventory).run().await
}

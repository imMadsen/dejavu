//! The jobs.
//!
//! To add one, create `jobs/<name>.rs` with
//! `pub async fn <name>(ctx: &mut JobContext<'_>, config: YourConfig) -> anyhow::Result<()>`,
//! then add a `pub mod <name>;` line below and a `.job("<name>", <name>)` line to the
//! inventory in `main.rs`. The config parameter is optional; take a tuple for
//! several. Override configs in the inventory, not here.
//!
//! A job runs another by passing its ctx and config on:
//! `other(ctx, config).await?` (see `update_host`).
//!
//! Hosts share data through a [`dejavu::Shared`] type: add to it, `sync`,
//! then read what every host added (see `get_kernels`).

use crate::{Host, Tag};

/// What a job of this example sees while it runs on one host.
pub type JobContext<'run> = dejavu::JobContext<'run, Host, Tag>;

pub mod get_kernels;
pub mod update_host;
pub mod update_motd;
pub mod update_sshd;

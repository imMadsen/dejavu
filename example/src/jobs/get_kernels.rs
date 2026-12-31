//! Example job that shares data between hosts: each host adds its kernel
//! release, and once all have, one of them prints every host's.

use std::mem;

use anyhow::Result;
use dejavu::JobContext;
use dejavu_std::{CommandOpts, command, debug};

/// What the hosts of one run share.
#[derive(Default)]
pub struct Kernels {
    /// Each host's name and kernel release.
    releases: Vec<(String, String)>,
    printed: bool,
}

impl dejavu::Shared for Kernels {}

pub async fn get_kernels(ctx: &mut JobContext<'_>) -> Result<()> {
    let read_only = CommandOpts {
        read_only: true,
        ..CommandOpts::default()
    };
    let release = command(ctx, "uname -r", read_only).await?.stdout.trim().to_owned();
    let host = ctx.host_name().to_owned();
    ctx.shared(|kernels: &mut Kernels| kernels.releases.push((host, release)));

    // Wait until every host has added its own.
    ctx.sync().await?;

    let summary = ctx.shared(|kernels: &mut Kernels| {
        if mem::replace(&mut kernels.printed, true) {
            return None;
        }
        kernels.releases.sort();
        let lines = kernels.releases.iter().map(|(host, release)| format!("{host} {release}"));
        Some(lines.collect::<Vec<_>>().join(", "))
    });
    
    if let Some(summary) = summary {
        debug(ctx, &format!("kernels: {summary}"));
    }
    Ok(())
}

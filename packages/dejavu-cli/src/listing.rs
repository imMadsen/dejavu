//! The `list-*` and `show-config` commands, which print to stdout.

use std::fmt::Display;
use std::io::{self, Write as _};

use anyhow::Result;
use dejavu::{Inventory, InventoryHost, Job, short_type_name};
use jiff::tz::TimeZone;

use crate::color::{BOLD, BOLD_RED, CYAN, DIM, GREEN, Painter, YELLOW};
use crate::names::tag_names;
use crate::record::{RunRecord, RunStore};

pub fn list_hosts<THost: Display, TTag: Display>(inventory: &Inventory<THost, TTag>) -> Result<()> {
    let hosts = inventory.hosts();
    let host_names: Vec<String> = hosts.iter().map(|entry| entry.host.to_string()).collect();
    let width = host_names.iter().map(String::len).max().unwrap_or(0);
    let paint = Painter::for_stream(&io::stdout());
    let mut stdout = io::stdout().lock();
    for (entry, name) in hosts.iter().zip(&host_names) {
        let ssh = &entry.ssh_config;
        let address = format!("{}@{}:{}", ssh.user, ssh.host, ssh.port);
        writeln!(
            stdout,
            "{}  {}  {}",
            paint.host(&format!("{name:width$}")),
            paint.paint(DIM, &address),
            paint.paint(CYAN, &tag_names(&entry.tags))
        )?;
    }
    Ok(())
}

pub fn list_jobs<THost, TTag>(inventory: &Inventory<THost, TTag>) -> Result<()> {
    let jobs = inventory.jobs();
    let width = jobs.iter().map(|job| job.name().len()).max().unwrap_or(0);
    let paint = Painter::for_stream(&io::stdout());
    let mut stdout = io::stdout().lock();
    for job in jobs {
        let configs: Vec<&str> = job.configs().iter().map(|name| short_type_name(name)).collect();
        writeln!(
            stdout,
            "{}  {}",
            paint.paint(BOLD, &format!("{:width$}", job.name())),
            paint.paint(DIM, &configs.join(", "))
        )?;
    }
    Ok(())
}

pub fn list_runs(store: &RunStore) -> Result<()> {
    let runs = store.list()?;
    let paint = Painter::for_stream(&io::stdout());
    let mut stdout = io::stdout().lock();
    let width = runs.iter().map(|run| run.id.len()).max().unwrap_or(0);
    for run in &runs {
        writeln!(
            stdout,
            "{}  {}  {}",
            paint.paint(BOLD, &format!("{:width$}", run.id)),
            paint.paint(DIM, &local_time(&run.record)),
            run_summary(paint, &run.record)
        )?;
    }
    Ok(())
}

/// When the run started, in local time.
pub fn local_time(record: &RunRecord) -> String {
    record
        .started
        .to_zoned_datetime(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// Such as `3 ok, 1 failed, 2 changed`.
pub fn run_summary(paint: Painter, record: &RunRecord) -> String {
    let tally = record.tally();
    let mut parts = vec![paint.paint(GREEN, &format!("{} ok", tally.ok))];
    if tally.failed + tally.unreachable > 0 {
        let text = format!("{} failed", tally.failed + tally.unreachable);
        parts.push(paint.paint(BOLD_RED, &text));
    }
    if tally.changed > 0 {
        parts.push(paint.paint(YELLOW, &format!("{} changed", tally.changed)));
    }
    parts.join(", ")
}

pub fn show_config<THost: Display, TTag: Display>(
    inventory: &Inventory<THost, TTag>,
    job: &Job<THost, TTag>,
    targets: &[&InventoryHost<THost, TTag>],
) -> Result<()> {
    let paint = Painter::for_stream(&io::stdout());
    let mut stdout = io::stdout().lock();
    if job.configs().is_empty() {
        writeln!(stdout, "{} takes no variables", job.name())?;
        return Ok(());
    }
    for (index, entry) in targets.iter().enumerate() {
        if index > 0 {
            writeln!(stdout)?;
        }
        writeln!(
            stdout,
            "{}  {}",
            paint.host(&entry.host.to_string()),
            paint.paint(CYAN, &tag_names(&entry.tags))
        )?;
        for explained in job.explain(inventory, &entry.host) {
            writeln!(
                stdout,
                "  {}  {}",
                paint.paint(BOLD, short_type_name(explained.type_name)),
                paint.paint(DIM, &format!("from {}", explained.layers.join(" < ")))
            )?;
            for line in explained.value.lines() {
                writeln!(stdout, "    {line}")?;
            }
        }
    }
    Ok(())
}

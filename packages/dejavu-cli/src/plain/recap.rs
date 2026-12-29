//! The summary printed after a run.

use std::io::{self, Write};

use crate::color::{BOLD, BOLD_GREEN, BOLD_RED, BOLD_YELLOW, DIM, GREEN, Painter, RED, YELLOW};
use crate::record::{HostOutcome, RunRecord};

/// Write what happened on each host, one line each with its notices under
/// it, then the totals.
pub fn recap<TWriter: Write>(out: &mut TWriter, paint: Painter, record: &RunRecord) -> io::Result<()> {
    let width = record.hosts.iter().map(|host| host.name.len()).max().unwrap_or(0);
    // `changed=0` is plain, more is yellow, as a change is worth a look.
    let counts = |steps: usize, changed: usize| {
        let changed_text = format!("changed={changed}");
        let changed_text = if changed == 0 {
            changed_text
        } else {
            paint.paint(YELLOW, &changed_text)
        };
        format!("{changed_text} {}", paint.paint(DIM, &format!("steps={steps}")))
    };
    // Padded before painting, so the escape codes do not upset the columns.
    let status = |color: &str, text: &str| paint.paint(color, &format!("{text:11}"));

    writeln!(out, "\n{}", paint.paint(BOLD, &format!("recap of {}:", record.job)))?;
    for host in &record.hosts {
        let line = match &host.outcome {
            Some(HostOutcome::Ok { steps, changed }) => {
                let color = if *changed == 0 { GREEN } else { YELLOW };
                format!("{}  {}", status(color, "ok"), counts(*steps, *changed))
            }
            Some(HostOutcome::Unreachable { error }) => {
                format!("{}  {}", status(BOLD_RED, "unreachable"), paint.paint(RED, error))
            }
            Some(HostOutcome::Failed { error, steps, changed }) => format!(
                "{}  {}  {}",
                status(BOLD_RED, "failed"),
                counts(*steps, *changed),
                paint.paint(RED, error)
            ),
            Some(HostOutcome::Stopped { steps, changed }) => {
                format!("{}  {}", status(YELLOW, "stopped"), counts(*steps, *changed))
            }
            Some(HostOutcome::Interrupted) | None => status(YELLOW, "interrupted"),
        };
        writeln!(out, "  {}  {line}", paint.host(&format!("{:width$}", host.name)))?;
        for notice in &host.notices {
            writeln!(out, "  {:width$}  {}", "", paint.paint(YELLOW, notice))?;
        }
    }

    let total = |count: usize, color: &str, label: &str| {
        let text = format!("{count} {label}");
        if count == 0 {
            paint.paint(DIM, &text)
        } else {
            paint.paint(color, &text)
        }
    };
    let tally = record.tally();
    writeln!(
        out,
        "{}; {}, {}, {}",
        total(tally.changed, BOLD_YELLOW, "changed"),
        total(tally.ok, BOLD_GREEN, "ok"),
        total(tally.unreachable, BOLD_RED, "unreachable"),
        total(tally.failed, BOLD_RED, "failed or stopped"),
    )
}

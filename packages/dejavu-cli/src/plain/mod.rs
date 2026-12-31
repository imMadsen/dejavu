//! Output for a terminal that is not interactive: a run printed as it goes, or
//! a saved run printed whole.

mod hidden;
mod prompt;
mod question;
mod recap;
mod stdin;

use std::io::{self, Write as _};

use anyhow::{Result, bail};

use crate::color::{BOLD, CYAN, DIM, GREEN, Painter, RED, YELLOW};
use crate::diff::{DiffLineKind, PreviewDiff, preview_diff};
use crate::record::{CommandRecord, HostRecord, SavedRun, StepRecord, StepState};
use crate::recorder::RunObserver;

pub use prompt::StepPrompt;
pub use question::QuestionPrompt;
pub use recap::recap;
pub use stdin::StdinLines;

/// Prints steps with their diffs, and with `--verbose` commands with their
/// output, as they happen.
pub struct PlainPrinter {
    painter: Painter,
    /// Off in step mode, where the prompt shows each step already.
    steps: bool,
    verbose: bool,
}

impl PlainPrinter {
    pub fn new(steps: bool, verbose: bool) -> Self {
        Self {
            painter: Painter::stderr(),
            steps,
            verbose,
        }
    }
}

impl RunObserver for PlainPrinter {
    #[expect(clippy::print_stderr, reason = "a hook has no way to report a failed write")]
    fn step(&self, host: &str, step: &StepRecord) {
        if self.steps {
            // One write, so the output of hosts running at once does not mix.
            eprint!("\n{}", step_text(self.painter, host, step));
        }
    }

    #[expect(clippy::print_stderr, reason = "a hook has no way to report a failed write")]
    fn command(&self, host: &str, command: &CommandRecord) {
        if self.verbose {
            eprint!("{}", command_text(self.painter, host, command));
        }
    }

    /// Always shown: the job asked for it.
    #[expect(clippy::print_stderr, reason = "a hook has no way to report a failed write")]
    fn print(&self, host: &str, message: &str) {
        eprint!("{}", print_text(self.painter, host, message));
    }
}

/// Print a saved run, or only its `hosts`: every step and diff, and with
/// `verbose` every command.
pub fn print_run(saved: &SavedRun, hosts: &[String], verbose: bool) -> Result<()> {
    let record = &saved.record;
    for wanted in hosts {
        if !record.hosts.iter().any(|host| host.name.eq_ignore_ascii_case(wanted)) {
            let known: Vec<&str> = record.hosts.iter().map(|host| host.name.as_str()).collect();
            bail!("the run has no host {wanted:?}; it ran on {}", known.join(", "));
        }
    }
    let paint = Painter::for_stream(&io::stdout());
    let mut out = io::stdout().lock();
    writeln!(out, "{} {}", paint.paint(BOLD, &record.job), paint.paint(DIM, &saved.id))?;
    let shown = record
        .hosts
        .iter()
        .filter(|host| hosts.is_empty() || hosts.iter().any(|wanted| host.name.eq_ignore_ascii_case(wanted)));
    for host in shown {
        for (index, step) in host.steps.iter().enumerate() {
            write_prints(&mut out, paint, host, index)?;
            write!(out, "\n{}", step_text(paint, &host.name, step))?;
            if verbose {
                write_commands(&mut out, paint, &host.name, &step.commands)?;
            }
        }
        write_prints(&mut out, paint, host, host.steps.len())?;
        if verbose {
            write_commands(&mut out, paint, &host.name, &host.loose)?;
        }
    }
    recap(&mut out, paint, record)?;
    Ok(())
}

fn write_commands<TWrite: io::Write>(
    out: &mut TWrite,
    paint: Painter,
    host: &str,
    commands: &[CommandRecord],
) -> io::Result<()> {
    for command in commands {
        write!(out, "{}", command_text(paint, host, command))?;
    }
    Ok(())
}

fn write_prints<TWrite: io::Write>(out: &mut TWrite, paint: Painter, host: &HostRecord, steps: usize) -> io::Result<()> {
    for print in host.prints_after(steps) {
        write!(out, "{}", print_text(paint, &host.name, &print.message))?;
    }
    Ok(())
}

/// A message the job printed, each of its lines tagged with the host.
pub fn print_text(paint: Painter, host: &str, message: &str) -> String {
    let tag = paint.host_tag(host);
    let mut text = String::new();
    for line in message.lines() {
        text.push_str(&tag);
        text.push(' ');
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// A step's summary, how it ended if it has, and a diff of its preview.
pub fn step_text(paint: Painter, host: &str, step: &StepRecord) -> String {
    let state = match step.state {
        StepState::Waiting | StepState::Applying => String::new(),
        StepState::Applied { changed: true } => paint.paint(YELLOW, " (changed)"),
        StepState::Applied { changed: false } => paint.paint(GREEN, " (no change)"),
        StepState::Declined => paint.paint(YELLOW, " (not applied)"),
        StepState::Failed => paint.paint(RED, " (failed)"),
    };
    let mut text = format!("{} {}{state}\n", paint.host_tag(host), paint.paint(BOLD, &step.summary));
    match preview_diff(step.preview.as_ref()) {
        PreviewDiff::Nothing => {}
        // Once applied, the state says so already.
        PreviewDiff::Unchanged if matches!(step.state, StepState::Applied { .. }) => {}
        PreviewDiff::Unchanged => {
            text.push_str(&paint.paint(DIM, "(no change)"));
            text.push('\n');
        }
        PreviewDiff::Lines(lines) => {
            for (kind, line) in lines {
                let color = match kind {
                    DiffLineKind::Header => BOLD,
                    DiffLineKind::Hunk => CYAN,
                    DiffLineKind::Added => GREEN,
                    DiffLineKind::Removed => RED,
                    DiffLineKind::Context => "",
                };
                text.push_str(&paint.paint(color, &line));
                text.push('\n');
            }
        }
    }
    text
}

/// A command, its exit status and its output.
pub fn command_text(paint: Painter, host: &str, command: &CommandRecord) -> String {
    let status = paint.paint(
        if command.success { GREEN } else { RED },
        &format!("({})", command.status),
    );
    let mut text = format!(
        "{} {} {status}\n",
        paint.host_tag(host),
        paint.paint(BOLD, &format!("$ {}", command.command))
    );
    for line in command.stdout.lines() {
        text.push_str("  ");
        text.push_str(line);
        text.push('\n');
    }
    for line in command.stderr.lines() {
        text.push_str(&paint.paint(RED, &format!("  {line}")));
        text.push('\n');
    }
    text
}

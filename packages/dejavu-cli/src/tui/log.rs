//! The log of one host: its steps, their diffs and its commands.

use ratatui::style::{Style, Stylize as _};
use ratatui::text::{Line, Span};

use super::run_view::{CommandDetail, LogOptions};
use crate::diff::{DiffLineKind, PreviewDiff, preview_diff};
use crate::record::{CommandRecord, HostOutcome, HostRecord, StepRecord, StepState};

pub fn host_lines(host: &HostRecord, options: LogOptions) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (index, step) in host.steps.iter().enumerate() {
        print_lines(&mut lines, host, index);
        if options.steps {
            step_lines(&mut lines, step, options.diffs);
        }
        if options.commands != CommandDetail::Hidden {
            for command in &step.commands {
                command_lines(&mut lines, command, options);
            }
        }
    }
    print_lines(&mut lines, host, host.steps.len());
    if options.commands != CommandDetail::Hidden {
        for command in &host.loose {
            command_lines(&mut lines, command, options);
        }
    }
    if lines.is_empty() && host.outcome.is_none() {
        lines.push(Line::from("connecting…"));
    }
    outcome_lines(&mut lines, host);
    lines
}

fn step_lines(lines: &mut Vec<Line<'static>>, step: &StepRecord, diffs: bool) {
    let state = match step.state {
        StepState::Waiting => Span::from(" waiting for approval: y applies it, n stops the run").yellow().bold(),
        StepState::Applying => Span::from(" applying").cyan(),
        StepState::Applied { changed: true } => Span::from(" changed").yellow(),
        StepState::Applied { changed: false } => Span::from(" no change").green(),
        StepState::Declined => Span::from(" not applied").yellow(),
        StepState::Failed => Span::from(" failed").red(),
    };
    lines.push(Line::from(vec![
        Span::from(format!("▸ {}", step.summary)).bold(),
        state,
    ]));
    if !diffs && step.state != StepState::Waiting {
        return;
    }
    match preview_diff(step.preview.as_ref()) {
        PreviewDiff::Nothing => {}
        PreviewDiff::Unchanged if matches!(step.state, StepState::Applied { .. }) => {}
        PreviewDiff::Unchanged => lines.push(Line::from("  (no change)")),
        PreviewDiff::Lines(diff) => {
            for (kind, text) in diff {
                let style = match kind {
                    DiffLineKind::Header => Style::new().bold(),
                    DiffLineKind::Hunk => Style::new().cyan(),
                    DiffLineKind::Added => Style::new().green(),
                    DiffLineKind::Removed => Style::new().red(),
                    DiffLineKind::Context => Style::new(),
                };
                lines.push(Line::styled(format!("  {}", untab(&text)), style));
            }
        }
    }
}

fn print_lines(lines: &mut Vec<Line<'static>>, host: &HostRecord, steps: usize) {
    for print in host.prints_after(steps) {
        for line in print.message.lines() {
            lines.push(Line::from(format!("» {}", untab(line))).magenta());
        }
    }
}

fn command_lines(lines: &mut Vec<Line<'static>>, command: &CommandRecord, options: LogOptions) {
    let indent = if options.steps { "  " } else { "" };
    let status = format!(" ({})", command.status);
    lines.push(Line::from(vec![
        Span::from(format!("{indent}$ {}", command.command)),
        if command.success {
            Span::from(status)
        } else {
            Span::from(status).red()
        },
    ]));
    if options.commands != CommandDetail::WithOutput {
        return;
    }
    for line in command.stdout.lines() {
        lines.push(Line::from(format!("{indent}    {}", untab(line))));
    }
    for line in command.stderr.lines() {
        lines.push(Line::from(format!("{indent}    {}", untab(line))).red());
    }
}

fn outcome_lines(lines: &mut Vec<Line<'static>>, host: &HostRecord) {
    let Some(outcome) = &host.outcome else {
        return;
    };
    let line = match outcome {
        HostOutcome::Ok { steps, changed } => {
            let text = format!("ok: {steps} steps, {changed} changed");
            if *changed == 0 {
                Line::from(text).green()
            } else {
                Line::from(text).yellow()
            }
        }
        HostOutcome::Unreachable { error } => Line::from(format!("unreachable: {error}")).red(),
        HostOutcome::Failed { error, steps, changed } => {
            Line::from(format!("failed after {steps} steps, {changed} changed: {error}")).red()
        }
        HostOutcome::Stopped { steps, changed } => {
            Line::from(format!("stopped after {steps} steps, {changed} changed")).yellow()
        }
        HostOutcome::Interrupted => Line::from("interrupted: the tool quit during the run").yellow(),
    };
    lines.push(Line::default());
    lines.push(line.bold());
    for notice in &host.notices {
        lines.push(Line::from(notice.clone()).yellow());
    }
}

/// Tabs as spaces, as the terminal would draw them out of place.
fn untab(text: &str) -> String {
    text.replace('\t', "    ")
}

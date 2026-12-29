//! Drawing each screen.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style, Stylize as _};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use super::app::{App, HomeFocus, Screen};
use super::log::host_lines;
use super::run_view::RunView;
use super::targets::{TargetItem, TargetPicker};
use crate::color::Painter;
use crate::listing::{local_time, run_summary};
use crate::record::{HostOutcome, HostRecord, HostStatus};

const SELECTED: Style = Style::new().fg(Color::White).bg(Color::Blue);

pub fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let [title, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    let help = match app.screen {
        Screen::Home => {
            draw_home(frame, app, body);
            "↑↓ move · tab jobs/runs · enter open · x delete run · X delete all runs · q quit"
        }
        Screen::Targets => {
            draw_targets(frame, app, body);
            "ctrl+y run · type hosts or tags, comma-separated · ↑↓ move · space/enter check · tab step mode · esc back"
        }
        Screen::Run => {
            if let Some(view) = &mut app.view {
                draw_run(frame, view, title, body);
            }
            "y apply step · n stop · a apply on all · ↑↓ host · pgup/pgdn scroll · ←→ pan · s steps · d diffs · c commands · o output · esc back"
        }
    };
    if !matches!(app.screen, Screen::Run) {
        frame.render_widget(Line::from(" dejavu").bold(), title);
    }
    let asking = app.questions.is_asking();
    if asking {
        app.questions.draw(frame, body);
    }
    let help = if asking { app.questions.help() } else { help };
    let footer_line = app.message.as_ref().map_or_else(
        || Line::from(format!(" {help}")),
        |message| Line::from(format!(" {message}")).yellow().bold(),
    );
    frame.render_widget(footer_line, footer);
}

fn titled(title: &str, focused: bool) -> Block<'static> {
    let block = Block::bordered().title(format!(" {title} "));
    if focused { block.cyan() } else { block }
}

fn draw_home(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let [jobs_area, runs_area] =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).areas(area);
    let jobs: Vec<ListItem<'_>> = app
        .catalog
        .jobs
        .iter()
        .map(|job| {
            ListItem::new(Line::from(vec![
                Span::from(job.name.clone()).bold(),
                Span::from(format!("  {}", job.configs.join(", "))),
            ]))
        })
        .collect();
    let jobs = List::new(jobs)
        .block(titled("Jobs", app.focus == HomeFocus::Jobs))
        .highlight_style(SELECTED);
    frame.render_stateful_widget(jobs, jobs_area, &mut app.jobs);

    let plain = Painter::plain();
    let runs: Vec<ListItem<'_>> = app
        .runs
        .iter()
        .map(|entry| {
            let record = entry.record.borrow();
            let when = if record.is_live() {
                Span::from("running now        ").cyan().bold()
            } else {
                Span::from(local_time(&record))
            };
            ListItem::new(Line::from(vec![
                when,
                Span::from(format!("  {}  ", record.job)).bold(),
                Span::from(run_summary(plain, &record)),
            ]))
        })
        .collect();
    let runs = List::new(runs)
        .block(titled("Runs", app.focus == HomeFocus::Runs))
        .highlight_style(SELECTED);
    frame.render_stateful_widget(runs, runs_area, &mut app.run_list);
}

fn draw_targets(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let Some(picker) = &mut app.targets else {
        return;
    };
    let [limit_area, mode_area, list_area] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(3),
        Constraint::Fill(1),
    ])
    .areas(area);

    let unknown = picker.unknown();
    let targets = picker.targets();
    let summary = if !unknown.is_empty() {
        Line::from(format!("no host or tag named {}", unknown.join(", "))).red()
    } else if picker.names().is_empty() {
        Line::from(format!("every host: {}", targets.join(", ")))
    } else if targets.is_empty() {
        Line::from("no host").red()
    } else {
        Line::from(format!("{} hosts: {}", targets.len(), targets.join(", ")))
    };
    let field = Line::from(vec![Span::from(picker.limit.clone()).bold(), Span::from("█").cyan()]);
    let limit = Paragraph::new(vec![field, summary]).block(titled(&format!("Run {} on", picker.job), true));
    frame.render_widget(limit, limit_area);

    let mode = if picker.stepping {
        Line::from(vec![
            Span::from("[x] step mode").yellow().bold(),
            Span::from("  each step waits for you: y applies it, n stops the run"),
        ])
    } else {
        Line::from(vec![
            Span::from("[ ] step mode").bold(),
            Span::from("  steps apply without asking; tab to approve each one"),
        ])
    };
    frame.render_widget(Paragraph::new(mode).block(titled("Mode", false)), mode_area);

    // One cursor runs through both boxes: the standard tags, then the rest.
    let standard_height = u16::try_from(picker.standard_count + 2).unwrap_or(u16::MAX);
    let [standard_area, list_area] =
        Layout::vertical([Constraint::Length(standard_height), Constraint::Fill(1)]).areas(list_area);
    let selected = picker.cursor.selected();
    let (standard_items, other_items) = picker.items.split_at(picker.standard_count);
    let standard = List::new(standard_items.iter().map(|item| target_item(picker, item)))
        .block(titled("Standard tags", false))
        .highlight_style(SELECTED);
    let mut standard_cursor = ListState::default().with_selected(selected.filter(|&index| index < picker.standard_count));
    frame.render_stateful_widget(standard, standard_area, &mut standard_cursor);

    let list = List::new(other_items.iter().map(|item| target_item(picker, item)))
        .block(titled("Hosts and tags", false))
        .highlight_style(SELECTED);
    let mut cursor = ListState::default().with_selected(selected.and_then(|index| index.checked_sub(picker.standard_count)));
    frame.render_stateful_widget(list, list_area, &mut cursor);
}

fn target_item(picker: &TargetPicker, item: &TargetItem) -> ListItem<'static> {
    let check = if picker.is_checked(item) { "[x] " } else { "[ ] " };
    let kind = if item.is_tag { "tag  " } else { "host " };
    ListItem::new(Line::from(vec![
        Span::from(check).cyan(),
        Span::from(kind),
        Span::from(item.name.clone()).bold(),
        Span::from(format!("  {}", item.detail)),
    ]))
}

fn draw_run(frame: &mut Frame<'_>, view: &mut RunView, title: Rect, area: Rect) {
    let record = view.record.borrow();
    let state = if record.is_live() {
        Span::from("running").cyan().bold()
    } else if record.all_ok() {
        Span::from("finished").green()
    } else {
        Span::from("finished with failures").red()
    };
    let mut heading = vec![
        Span::from(" dejavu · ").bold(),
        Span::from(record.job.clone()).bold(),
        Span::from(format!(" · {} · ", local_time(&record))),
        state,
    ];
    if record.stepping {
        heading.push(Span::from(" · step mode").yellow());
    }
    frame.render_widget(Line::from(heading), title);

    let width = record.hosts.iter().map(|host| host.name.len()).max().unwrap_or(0);
    let hosts_width = u16::try_from(width + 6).unwrap_or(u16::MAX);
    let [hosts_area, log_area] =
        Layout::horizontal([Constraint::Length(hosts_width), Constraint::Fill(1)]).areas(area);
    let items: Vec<ListItem<'_>> = record.hosts.iter().map(host_item).collect();
    let list = List::new(items)
        .block(titled("Hosts", true))
        .highlight_style(SELECTED);
    frame.render_stateful_widget(list, hosts_area, &mut view.hosts);

    let Some(host) = view.hosts.selected().and_then(|index| record.hosts.get(index)) else {
        return;
    };
    let lines = host_lines(host, view.options);
    let height = usize::from(log_area.height.saturating_sub(2));
    let bottom = lines.len().saturating_sub(height);
    if view.follow || view.scroll >= bottom {
        view.scroll = bottom;
        view.follow = true;
    }
    let scroll = u16::try_from(view.scroll).unwrap_or(u16::MAX);
    let log = Paragraph::new(lines)
        .block(titled(&host.name, false))
        .scroll((scroll, view.hscroll));
    frame.render_widget(log, log_area);
}

fn host_item(host: &HostRecord) -> ListItem<'static> {
    let mark = match host.status() {
        HostStatus::Running => Span::from("… ").cyan(),
        HostStatus::Waiting => Span::from("? ").yellow().bold(),
        HostStatus::Done(HostOutcome::Ok { changed: 0, .. }) => Span::from("✓ ").green(),
        HostStatus::Done(HostOutcome::Ok { .. }) => Span::from("✓ ").yellow(),
        HostStatus::Done(HostOutcome::Failed { .. } | HostOutcome::Unreachable { .. }) => Span::from("✗ ").red(),
        HostStatus::Done(HostOutcome::Stopped { .. } | HostOutcome::Interrupted) => Span::from("■ ").yellow(),
    };
    ListItem::new(Line::from(vec![mark, Span::from(host.name.clone())]))
}

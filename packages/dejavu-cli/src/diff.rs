//! A step's preview as a unified diff, for any front end to color.

use similar::TextDiff;

use crate::record::PreviewRecord;

#[derive(Clone, Copy)]
pub enum DiffLineKind {
    Header,
    Hunk,
    Added,
    Removed,
    Context,
}

pub enum PreviewDiff {
    /// The step has no state to compare.
    Nothing,
    Unchanged,
    Lines(Vec<(DiffLineKind, String)>),
}

pub fn preview_diff(preview: Option<&PreviewRecord>) -> PreviewDiff {
    let Some(preview) = preview else {
        return PreviewDiff::Nothing;
    };
    let (before, after) = (preview.before.as_deref(), preview.after.as_deref());
    if before.is_none() && after.is_none() {
        return PreviewDiff::Nothing;
    }
    if before == after {
        return PreviewDiff::Unchanged;
    }
    let old_header = if before.is_some() { "current" } else { "(does not exist)" };
    let new_header = if after.is_some() { "new" } else { "(deleted)" };
    let unified = TextDiff::from_lines(before.unwrap_or(""), after.unwrap_or(""))
        .unified_diff()
        .context_radius(3)
        .header(old_header, new_header)
        .to_string();
    let lines = unified
        .lines()
        .map(|line| {
            let kind = match line {
                _ if line.starts_with("+++") || line.starts_with("---") => DiffLineKind::Header,
                _ if line.starts_with('+') => DiffLineKind::Added,
                _ if line.starts_with('-') => DiffLineKind::Removed,
                _ if line.starts_with("@@") => DiffLineKind::Hunk,
                _ => DiffLineKind::Context,
            };
            (kind, line.to_owned())
        })
        .collect();
    PreviewDiff::Lines(lines)
}

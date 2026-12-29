//! Picking the hosts and tags to run a job on, and whether to step through it.

use ratatui::widgets::ListState;

use crate::launcher::{Catalog, RunRequest};

/// A limit typed as `database,development`, and a checklist that edits it:
/// the standard tags, then the inventory's own tags, then hosts. An empty
/// limit means every host.
pub struct TargetPicker {
    pub job: String,
    pub limit: String,
    pub stepping: bool,
    pub items: Vec<TargetItem>,
    /// How many of `items`, from the start, are standard tags.
    pub standard_count: usize,
    pub cursor: ListState,
}

pub struct TargetItem {
    pub name: String,
    pub is_tag: bool,
    /// For a tag, its hosts; for a host, its tags but the standard ones.
    pub detail: String,
    /// For a host, its tags.
    pub tags: Vec<String>,
}

impl TargetPicker {
    pub fn new(job: &str, catalog: &Catalog, stepping: bool) -> Self {
        let hosts = &catalog.hosts;
        let is_standard = |tag: &String| catalog.standard_tags.contains(tag);
        let mut tags: Vec<&String> = hosts
            .iter()
            .flat_map(|host| &host.tags)
            .filter(|tag| !is_standard(tag))
            .collect();
        tags.sort();
        tags.dedup();
        let standard: Vec<&String> = catalog
            .standard_tags
            .iter()
            .filter(|tag| hosts.iter().any(|host| host.tags.contains(tag)))
            .collect();
        let standard_count = standard.len();
        let tag_items = standard.into_iter().chain(tags).map(|tag| {
            let members: Vec<&str> = hosts
                .iter()
                .filter(|host| host.tags.contains(tag))
                .map(|host| host.name.as_str())
                .collect();
            TargetItem {
                name: tag.clone(),
                is_tag: true,
                detail: members.join(", "),
                tags: Vec::new(),
            }
        });
        let host_items = hosts.iter().map(|host| TargetItem {
            name: host.name.clone(),
            is_tag: false,
            detail: host
                .tags
                .iter()
                .filter(|tag| !is_standard(tag))
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", "),
            tags: host.tags.clone(),
        });
        Self {
            job: job.to_owned(),
            limit: String::new(),
            stepping,
            items: tag_items.chain(host_items).collect(),
            standard_count,
            cursor: ListState::default().with_selected(Some(0)),
        }
    }

    /// The names typed, without blanks.
    pub fn names(&self) -> Vec<&str> {
        self.limit
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect()
    }

    pub fn is_checked(&self, item: &TargetItem) -> bool {
        self.names().iter().any(|name| name.eq_ignore_ascii_case(&item.name))
    }

    /// The names typed that are neither a host nor a tag.
    pub fn unknown(&self) -> Vec<&str> {
        self.names()
            .into_iter()
            .filter(|name| !self.items.iter().any(|item| item.name.eq_ignore_ascii_case(name)))
            .collect()
    }

    /// The hosts the limit selects.
    pub fn targets(&self) -> Vec<&str> {
        let names = self.names();
        let is_named = |wanted: &str| names.iter().any(|name| name.eq_ignore_ascii_case(wanted));
        self.items
            .iter()
            .filter(|item| !item.is_tag)
            .filter(|host| names.is_empty() || is_named(&host.name) || host.tags.iter().any(|tag| is_named(tag)))
            .map(|host| host.name.as_str())
            .collect()
    }

    /// Add the item under the cursor to the limit, or take it out.
    pub fn toggle(&mut self) {
        let Some(item) = self.cursor.selected().and_then(|index| self.items.get(index)) else {
            return;
        };
        let mut names: Vec<String> = self.names().into_iter().map(str::to_owned).collect();
        let count = names.len();
        names.retain(|name| !name.eq_ignore_ascii_case(&item.name));
        if names.len() == count {
            names.push(item.name.clone());
        }
        self.limit = names.join(",");
    }

    pub fn type_char(&mut self, typed: char) {
        if !typed.is_control() {
            self.limit.push(typed);
        }
    }

    pub fn erase(&mut self) {
        self.limit.pop();
    }

    pub fn request(&self) -> RunRequest {
        RunRequest {
            job: self.job.clone(),
            limit: self.names().into_iter().map(str::to_owned).collect(),
            stepping: self.stepping,
        }
    }
}

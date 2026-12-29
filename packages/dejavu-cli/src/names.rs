//! Matching and listing names of hosts, tags and jobs.

use std::fmt::Display;

/// The tags' names, separated by commas, or `-` for none.
pub fn tag_names<TTag: Display>(tags: &[TTag]) -> String {
    if tags.is_empty() {
        return "-".to_owned();
    }
    tags.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The item whose name matches `name`, without regard to case.
pub fn find<'a, TItem, TNameOf>(items: &'a [TItem], name: &str, name_of: TNameOf) -> Option<&'a TItem>
where
    TNameOf: Fn(&TItem) -> &String,
{
    items
        .iter()
        .find(|item| name_of(item).eq_ignore_ascii_case(name))
}

/// The names, separated by commas.
pub fn names<'a, TNames: Iterator<Item = &'a String>>(names: TNames) -> String {
    names.map(String::as_str).collect::<Vec<_>>().join(", ")
}

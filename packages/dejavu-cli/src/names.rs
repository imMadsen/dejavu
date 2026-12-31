//! Matching and listing names of hosts, tags and jobs.

use dejavu::{Inventory, InventoryHost};

/// The names of the host's tags, separated by commas.
pub fn tag_names(inventory: &Inventory, host: &InventoryHost) -> String {
    host.tags
        .iter()
        .map(|tag| inventory.tag_name(*tag))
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

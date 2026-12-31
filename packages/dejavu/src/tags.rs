use std::any::{TypeId, type_name};
use std::fmt::{self, Display};

use crate::hosts::kebab_case;
use crate::vars::short_type_name;

/// A label for a group of hosts, such as every database server.
///
/// Each tag is a type of its own, so a tag that does not exist does not
/// compile, and a collection can export tags for you to import:
///
/// ```
/// use dejavu::Tag;
///
/// pub struct Production;
///
/// impl Tag for Production {}
/// ```
///
/// Give a host its tags in [`hosts!`](crate::hosts), and list every tag you
/// use with [`Inventory::tag`](crate::Inventory::tag).
///
/// A tag is named after its type in kebab case: `AppServer` is `app-server`.
/// Two tags of the same name from different crates are still different tags.
pub trait Tag: 'static {}

/// Every host. The first of the tags every inventory has.
pub struct Global;

impl Tag for Global {}

/// The machine dejavu runs on: the host named `Localhost`.
pub struct Local;

impl Tag for Local {}

/// Every host but the machine dejavu runs on.
pub struct Remote;

impl Tag for Remote {}

/// Any [`Tag`], with its type erased so that different tags fit in one list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AnyTag {
    id: TypeId,
    type_name: &'static str,
}

impl AnyTag {
    /// The tag `TTag`.
    #[must_use]
    pub fn of<TTag: Tag>() -> Self {
        Self {
            id: TypeId::of::<TTag>(),
            type_name: type_name::<TTag>(),
        }
    }

    /// Its full type name, such as `dejavu_postgres::PostgresNode`, which no
    /// other tag has.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        self.type_name
    }
}

impl<TTag: Tag> From<TTag> for AnyTag {
    fn from(_tag: TTag) -> Self {
        Self::of::<TTag>()
    }
}

/// Its short name, such as `postgres-node`.
impl Display for AnyTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&kebab_case(short_type_name(self.type_name)))
    }
}

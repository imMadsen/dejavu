use crate::StandardTag;

/// Declare the hosts of an inventory once: an enum of them, each with how to
/// reach it and its tags. Pass them to [`Inventory::new`](crate::Inventory::new)
/// with `Host::all()`. The tags must be declared with [`tags!`](crate::tags).
///
/// Every host is tagged `Global` before the tags you give it, and then `Local`
/// if its variant is named `Localhost`, or `Remote` if not.
///
/// A host is named after its variant in kebab case: `AppServer` is `app-server`.
///
/// ```ignore
/// dejavu::hosts! {
///     pub enum Host: Tag {
///         Localhost => localhost(), [Tag::Application],
///         AppServer => ssh_config(2222), [Tag::Production, Tag::Application],
///         DatabaseServer => ssh_config(2223), [Tag::Production, Tag::Database],
///     }
/// }
/// ```
#[macro_export]
macro_rules! hosts {
    (
        $(#[$meta:meta])*
        $vis:vis enum $host:ident: $tag:ty {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident => $ssh_config:expr, [$($tags:expr),* $(,)?]
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq)]
        $vis enum $host {
            $($(#[$variant_meta])* $variant,)*
        }

        impl $host {
            /// Every host, with how to reach it and its tags.
            #[must_use]
            $vis fn all() -> ::std::vec::Vec<$crate::InventoryHost<Self, $tag>> {
                ::std::vec![$($crate::InventoryHost {
                    host: Self::$variant,
                    ssh_config: $ssh_config,
                    tags: ::std::vec![
                        <$tag as $crate::StandardTag>::GLOBAL,
                        $crate::__private::location_tag(::core::stringify!($variant)),
                        $($tags),*
                    ],
                },)*]
            }
        }

        impl ::core::fmt::Display for $host {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                let name = match self {
                    $(Self::$variant => ::core::stringify!($variant),)*
                };
                f.write_str(&$crate::__private::kebab_case(name))
            }
        }

        impl ::core::convert::From<$host> for $crate::OverrideTarget<$host, $tag> {
            fn from(host: $host) -> Self {
                Self::Host(host)
            }
        }

        impl ::core::convert::From<$tag> for $crate::OverrideTarget<$host, $tag> {
            fn from(tag: $tag) -> Self {
                Self::Tag(tag)
            }
        }
    };
}

/// `Local` for the host variant named `Localhost`, `Remote` for any other.
#[must_use]
pub fn location_tag<TTag: StandardTag>(variant: &str) -> TTag {
    if variant == "Localhost" { TTag::LOCAL } else { TTag::REMOTE }
}

/// `name` in kebab case: `AppServer` becomes `app-server`.
#[must_use]
pub fn kebab_case(name: &str) -> String {
    let mut kebab = String::with_capacity(name.len() + 4);
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            kebab.push('-');
        }
        kebab.extend(character.to_lowercase());
    }
    kebab
}

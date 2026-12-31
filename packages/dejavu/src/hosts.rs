use crate::tags::{AnyTag, Local, Remote};

/// Declare the hosts of an inventory once: an enum of them, each with how to
/// reach it and its [tags](crate::Tag). Pass them to
/// [`Inventory::new`](crate::Inventory::new) with `Host::all()`.
///
/// Every host is also tagged [`Global`](crate::Global), and
/// [`Local`](crate::Local) if its variant is named `Localhost`, or
/// [`Remote`](crate::Remote) if not.
///
/// A host is named after its variant in kebab case: `AppServer` is `app-server`.
///
/// ```ignore
/// dejavu::hosts! {
///     pub enum Host {
///         Localhost => localhost(), [Application],
///         AppServer => ssh_config(2222), [Production, Application],
///         DatabaseServer => ssh_config(2223), [Production, Database],
///     }
/// }
/// ```
#[macro_export]
macro_rules! hosts {
    (
        $(#[$meta:meta])*
        $vis:vis enum $host:ident {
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
            $vis fn all() -> ::std::vec::Vec<$crate::InventoryHost> {
                ::std::vec![$($crate::InventoryHost {
                    name: ::std::string::ToString::to_string(&Self::$variant),
                    ssh_config: $ssh_config,
                    tags: ::std::vec![
                        $crate::AnyTag::of::<$crate::Global>(),
                        $crate::__private::location_tag(::core::stringify!($variant)),
                        $($crate::AnyTag::from($tags)),*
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

        impl ::core::convert::From<$host> for $crate::OverrideTarget {
            fn from(host: $host) -> Self {
                Self::Host(::std::string::ToString::to_string(&host))
            }
        }
    };
}

/// `Local` for the host variant named `Localhost`, `Remote` for any other.
#[must_use]
pub fn location_tag(variant: &str) -> AnyTag {
    if variant == "Localhost" { AnyTag::of::<Local>() } else { AnyTag::of::<Remote>() }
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

/// The tags every inventory has, which [`tags!`](crate::tags) declares and
/// [`hosts!`](crate::hosts) gives out: every host is `global`, and each is
/// either `local`, this machine, or `remote`.
pub trait StandardTag {
    /// Every host.
    const GLOBAL: Self;
    /// The machine dejavu runs on.
    const LOCAL: Self;
    /// Every host but the machine dejavu runs on.
    const REMOTE: Self;
}

/// Declare the tags of an inventory once: an enum of them, ordered as written,
/// so overrides of later tags win over earlier ones.
///
/// The standard tags `Global`, `Local` and `Remote` come first, before the
/// ones you write; see [`StandardTag`](crate::StandardTag).
///
/// A tag is named after its variant in kebab case: `AppServer` is `app-server`.
///
/// ```ignore
/// dejavu::tags! {
///     pub enum Tag {
///         Production,
///         Database,
///     }
/// }
/// ```
#[macro_export]
macro_rules! tags {
    (
        $(#[$meta:meta])*
        $vis:vis enum $tag:ident {
            $($(#[$variant_meta:meta])* $variant:ident),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        $vis enum $tag {
            /// Every host.
            Global,
            /// The machine dejavu runs on.
            Local,
            /// Every host but the machine dejavu runs on.
            Remote,
            $($(#[$variant_meta])* $variant,)*
        }

        impl $crate::StandardTag for $tag {
            const GLOBAL: Self = Self::Global;
            const LOCAL: Self = Self::Local;
            const REMOTE: Self = Self::Remote;
        }

        impl ::core::fmt::Display for $tag {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                let name = match self {
                    Self::Global => "Global",
                    Self::Local => "Local",
                    Self::Remote => "Remote",
                    $(Self::$variant => ::core::stringify!($variant),)*
                };
                f.write_str(&$crate::__private::kebab_case(name))
            }
        }
    };
}

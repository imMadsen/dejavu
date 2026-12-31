use std::any::type_name;
use std::fmt::Debug;

use anyhow::Result;

use crate::inventory::{AnyOverride, Inventory};

/// Variables a job reads, resolved per host from the inventory's overrides.
/// `Debug` is how `show-config` prints them.
///
/// Derive it, along with `Debug` and `Default`. Every field's type must
/// implement [`FromArg`](crate::FromArg) and `Clone`:
///
/// ```
/// use dejavu::Config;
///
/// #[derive(Debug, Default, Config)]
/// pub struct MotdConfig {
///     /// An extra line under the greeting.
///     pub environment: String,
///     /// Asked for when no override sets it.
///     pub owner: Option<String>,
/// }
/// ```
pub trait Config: Default + Debug + 'static {
    /// An override that sets `field`, matched ignoring case, to `value` read
    /// with [`FromArg`](crate::FromArg).
    ///
    /// # Errors
    ///
    /// If there is no such field, or `value` is not a value of its type.
    fn parse_override(field: &str, value: &str) -> Result<ConfigOverride<Self>>;
}

/// An override of a `TConfig`, as [`Config::parse_override`] makes it.
pub type ConfigOverride<TConfig> = Box<dyn Fn(&mut TConfig)>;

/// A type name without its module path, such as `SshdConfig` for
/// `app::jobs::SshdConfig`.
#[must_use]
pub fn short_type_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// Whether `config` names the type `type_name`, by its short or its full
/// name, ignoring case.
pub fn names_config(type_name: &str, config: &str) -> bool {
    short_type_name(type_name).eq_ignore_ascii_case(config) || type_name.eq_ignore_ascii_case(config)
}

/// How a config's value on a host came about.
pub struct Explanation {
    /// The config's full type name, such as `app::jobs::SshdConfig`.
    pub type_name: &'static str,
    /// The layers that applied, lowest first.
    pub layers: Vec<String>,
    /// The resolved value.
    pub value: String,
}

/// What a job takes: one [`Config`], a tuple of them, or `()` for none.
pub trait Vars: Sized {
    /// The variables for `host`.
    fn resolve(inventory: &Inventory, host: &str) -> Self;

    /// How each config's value for `host` came about.
    fn explain(inventory: &Inventory, host: &str) -> Vec<Explanation>;

    /// The full type names of the configs.
    fn type_names() -> Vec<&'static str>;

    /// An override that sets `field` to `value` of the config named `config`,
    /// its [short type name](short_type_name) or full type name matched
    /// ignoring case; `None` if none of these configs is named so.
    fn override_named(config: &str, field: &str, value: &str) -> Option<Result<AnyOverride>>;
}

fn override_one<TConfig: Config>(config: &str, field: &str, value: &str) -> Option<Result<AnyOverride>> {
    names_config(type_name::<TConfig>(), config).then(|| TConfig::parse_override(field, value).map(AnyOverride::new))
}

fn explain_one<TConfig>(inventory: &Inventory, host: &str) -> Explanation
where
    TConfig: Config,
{
    let (value, layers) = inventory.resolve::<TConfig>(host);
    Explanation {
        type_name: type_name::<TConfig>(),
        layers: std::iter::once("default".to_owned()).chain(layers).collect(),
        value: format!("{value:#?}"),
    }
}

impl Vars for () {
    fn resolve(_inventory: &Inventory, _host: &str) -> Self {
    }

    fn explain(_inventory: &Inventory, _host: &str) -> Vec<Explanation> {
        Vec::new()
    }

    fn type_names() -> Vec<&'static str> {
        Vec::new()
    }

    fn override_named(_config: &str, _field: &str, _value: &str) -> Option<Result<AnyOverride>> {
        None
    }
}

impl<TConfig: Config> Vars for TConfig {
    fn resolve(inventory: &Inventory, host: &str) -> Self {
        inventory.resolve::<Self>(host).0
    }

    fn explain(inventory: &Inventory, host: &str) -> Vec<Explanation> {
        vec![explain_one::<Self>(inventory, host)]
    }

    fn type_names() -> Vec<&'static str> {
        vec![type_name::<Self>()]
    }

    fn override_named(config: &str, field: &str, value: &str) -> Option<Result<AnyOverride>> {
        override_one::<Self>(config, field, value)
    }
}

macro_rules! impl_vars_for_tuple {
    ($($config:ident),+) => {
        impl<$($config: Config),+> Vars for ($($config,)+) {
            fn resolve(inventory: &Inventory, host: &str) -> Self {
                ($(inventory.resolve::<$config>(host).0,)+)
            }

            fn explain(inventory: &Inventory, host: &str) -> Vec<Explanation> {
                vec![$(explain_one::<$config>(inventory, host)),+]
            }

            fn type_names() -> Vec<&'static str> {
                vec![$(type_name::<$config>()),+]
            }

            fn override_named(config: &str, field: &str, value: &str) -> Option<Result<AnyOverride>> {
                None$(.or_else(|| override_one::<$config>(config, field, value)))+
            }
        }
    };
}

impl_vars_for_tuple!(TFirst, TSecond);
impl_vars_for_tuple!(TFirst, TSecond, TThird);
impl_vars_for_tuple!(TFirst, TSecond, TThird, TFourth);

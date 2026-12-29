use std::any::type_name;
use std::fmt::{Debug, Display};

use anyhow::Result;

use crate::inventory::{AnyOverride, Inventory};

/// Variables a job reads, resolved per host from the inventory's overrides.
/// `Debug` is how `show-config` prints them. Declare one with
/// [`config!`](crate::config), which implements this trait.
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
    fn resolve<THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Self
    where
        THost: PartialEq + Display,
        TTag: Ord + Display;

    /// How each config's value for `host` came about.
    fn explain<THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Vec<Explanation>
    where
        THost: PartialEq + Display,
        TTag: Ord + Display;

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

fn explain_one<TConfig, THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Explanation
where
    TConfig: Config,
    THost: PartialEq + Display,
    TTag: Ord + Display,
{
    let (value, layers) = inventory.resolve::<TConfig>(host);
    Explanation {
        type_name: type_name::<TConfig>(),
        layers: std::iter::once("default".to_owned()).chain(layers).collect(),
        value: format!("{value:#?}"),
    }
}

impl Vars for () {
    fn resolve<THost, TTag>(_inventory: &Inventory<THost, TTag>, _host: &THost) -> Self
    where
        THost: PartialEq + Display,
        TTag: Ord + Display,
    {
    }

    fn explain<THost, TTag>(_inventory: &Inventory<THost, TTag>, _host: &THost) -> Vec<Explanation>
    where
        THost: PartialEq + Display,
        TTag: Ord + Display,
    {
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
    fn resolve<THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Self
    where
        THost: PartialEq + Display,
        TTag: Ord + Display,
    {
        inventory.resolve::<Self>(host).0
    }

    fn explain<THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Vec<Explanation>
    where
        THost: PartialEq + Display,
        TTag: Ord + Display,
    {
        vec![explain_one::<Self, THost, TTag>(inventory, host)]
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
            fn resolve<THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Self
            where
                THost: PartialEq + Display,
                TTag: Ord + Display,
            {
                ($(inventory.resolve::<$config>(host).0,)+)
            }

            fn explain<THost, TTag>(inventory: &Inventory<THost, TTag>, host: &THost) -> Vec<Explanation>
            where
                THost: PartialEq + Display,
                TTag: Ord + Display,
            {
                vec![$(explain_one::<$config, THost, TTag>(inventory, host)),+]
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

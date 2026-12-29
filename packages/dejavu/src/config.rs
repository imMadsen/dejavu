use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};

/// Declare a [`Config`](crate::Config): the struct, and its fields by name,
/// so a field can be overridden from text, such as `-e MotdConfig.owner=Ana`
/// on the command line. Every field's type implements [`FromArg`] and `Clone`.
///
/// ```ignore
/// dejavu::config! {
///     #[derive(Debug, Default)]
///     pub struct MotdConfig {
///         /// An extra line under the greeting.
///         pub environment: String,
///         /// Asked for when no override sets it.
///         pub owner: Option<String>,
///     }
/// }
/// ```
#[macro_export]
macro_rules! config {
    (
        $(#[$meta:meta])*
        $vis:vis struct $config:ident {
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $field:ident: $ty:ty
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $config {
            $($(#[$field_meta])* $field_vis $field: $ty,)*
        }

        impl $crate::Config for $config {
            fn parse_override(field: &str, value: &str) -> $crate::__private::Result<$crate::ConfigOverride<Self>> {
                $(
                    if field.eq_ignore_ascii_case(stringify!($field)) {
                        let parsed: $ty = $crate::FromArg::from_arg(value)?;
                        return Ok(Box::new(move |config: &mut Self| {
                            config.$field = ::core::clone::Clone::clone(&parsed);
                        }));
                    }
                )*
                let fields: &[&str] = &[$(stringify!($field)),*];
                $crate::__private::bail!(
                    "{} has no field {field:?} to set to {value:?}; its fields: {}",
                    stringify!($config),
                    fields.join(", ")
                )
            }
        }
    };
}

/// A value of a config field, read from text such as a command line argument.
pub trait FromArg: Sized {
    /// The value `text` stands for.
    ///
    /// # Errors
    ///
    /// If `text` is not a value of this type.
    fn from_arg(text: &str) -> Result<Self>;
}

macro_rules! from_arg_by_parse {
    ($($ty:ty),+) => {
        $(
            impl FromArg for $ty {
                fn from_arg(text: &str) -> Result<Self> {
                    text.parse()
                        .with_context(|| format!("{text:?} is not a {}", stringify!($ty)))
                }
            }
        )+
    };
}

from_arg_by_parse!(String, PathBuf, u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, f32, f64);

/// `yes`, `y`, `true` or `1`, and `no`, `n`, `false` or `0`, ignoring case.
impl FromArg for bool {
    fn from_arg(text: &str) -> Result<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" | "true" | "1" => Ok(true),
            "n" | "no" | "false" | "0" => Ok(false),
            _ => bail!("{text:?} is not yes or no"),
        }
    }
}

/// Always `Some`: a field is set to nothing by leaving it unset.
impl<TValue: FromArg> FromArg for Option<TValue> {
    fn from_arg(text: &str) -> Result<Self> {
        TValue::from_arg(text).map(Some)
    }
}

/// Separated by commas, such as `root,admin`; nothing for empty text.
impl<TValue: FromArg> FromArg for Vec<TValue> {
    fn from_arg(text: &str) -> Result<Self> {
        if text.is_empty() {
            return Ok(Self::new());
        }
        text.split(',').map(|item| TValue::from_arg(item.trim())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::FromArg as _;
    use crate::Config as _;

    crate::config! {
        #[derive(Debug, Default)]
        struct TestConfig {
            port: u16,
            owner: Option<String>,
            users: Vec<String>,
        }
    }

    fn set(field: &str, value: &str) -> anyhow::Result<TestConfig> {
        let apply = TestConfig::parse_override(field, value)?;
        let mut config = TestConfig::default();
        apply(&mut config);
        Ok(config)
    }

    #[test]
    fn sets_a_field_by_name_ignoring_case() {
        assert_eq!(set("Port", "2222").unwrap().port, 2222, "read as a number");
        assert_eq!(set("owner", "Ana").unwrap().owner.as_deref(), Some("Ana"), "an option is set");
        assert_eq!(set("users", "root, ana").unwrap().users, ["root", "ana"], "split on commas");
    }

    #[test]
    fn rejects_unknown_fields_and_bad_values() {
        assert!(set("nope", "1").is_err(), "no such field");
        assert!(set("port", "high").is_err(), "not a port");
    }

    #[test]
    fn reads_yes_and_no() {
        assert!(bool::from_arg(" Yes ").unwrap(), "yes is true");
        assert!(!bool::from_arg("0").unwrap(), "0 is false");
        assert!(bool::from_arg("maybe").is_err(), "maybe is neither");
    }
}

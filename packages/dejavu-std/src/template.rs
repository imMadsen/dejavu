use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use dejavu::{JobContext, TextValue};

use crate::copy::Labeled;
use crate::file::{FileOpts, FileOutcome, FileState, FileStep};

/// The values that fill in a [`template!`](crate::template!), by name.
///
/// Make them with [`vars!`](crate::vars), or with [`TemplateVars::new`] and [`TemplateVars::set`].
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TemplateVars {
    values: BTreeMap<String, String>,
}

impl TemplateVars {
    /// No values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Set `name` to `value`, replacing any value it had: anything that
    /// implements `Display`, or a [`Secret`](dejavu::Secret), which is masked
    /// in the log.
    #[must_use]
    #[expect(clippy::needless_pass_by_value, reason = "so numbers and texts can be written without a `&`")]
    pub fn set<TValue: TextValue>(mut self, name: &str, value: TValue) -> Self {
        self.values.insert(name.to_owned(), value.to_text());
        self
    }

    /// The value of `name`, if it has one.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }
}

/// Make [`TemplateVars`]. Each named value fills the placeholder of the same name; a
/// name on its own uses the variable of that name.
///
/// ```ignore
/// let port = 22;
/// let vars = vars! { port };
/// let vars = vars! { port = 22, users = users.join(",") };
/// ```
#[macro_export]
macro_rules! vars {
    // helper rules: pick the explicit value, or fall back to the variable with the same name
    (@val $key:ident) => { $key };
    (@val $key:ident, $val:expr) => { $val };

    ($($key:ident $(= $val:expr)?),* $(,)?) => {
        $crate::TemplateVars::new()
            $(.set(stringify!($key), &$crate::vars!(@val $key $(, $val)?)))*
    };
}

/// Fill in `text`: each `{name}` becomes the value of `name` in `vars`. Write
/// `{{` and `}}` for literal braces.
///
/// # Errors
///
/// If a placeholder names no value in `vars`, a `{` is not closed, or a `}`
/// stands alone.
pub fn render(text: &str, vars: &TemplateVars) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.next_if_eq(&'{').is_some() => out.push('{'),
            '}' if chars.next_if_eq(&'}').is_some() => out.push('}'),
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => name.push(c),
                        None => bail!("a {{ is not closed by a }}"),
                    }
                }
                let value = vars
                    .get(name.trim())
                    .with_context(|| format!("no value for {{{name}}}"))?;
                out.push_str(value);
            }
            '}' => bail!("a }} without a {{; write }}}} for a literal }}"),
            c => out.push(c),
        }
    }
    Ok(out)
}

/// Fill in the template file `src` of your crate and write it to `dest` on
/// the job's host, and evaluate to a future of its [`FileOutcome`].
///
/// `src` is a string literal, relative to the directory of the `Cargo.toml` of
/// the crate that calls this, so a collection's templates go with it. The file
/// is built into the program, and must be UTF-8. `vars` fill it in as
/// [`render`] says, and `dest` gets the owner and permissions of `opts`. Only
/// what differs is changed.
///
/// ```ignore
/// template!(ctx, "templates/sshd_config", "/etc/ssh/sshd_config", &vars! { port = 22 }, FileOpts::default()).await?;
/// ```
///
/// # Errors
///
/// If `src` cannot be filled in, or for the reasons [`file`](crate::file)
/// gives. A missing `src` fails to compile.
#[macro_export]
macro_rules! template {
    ($ctx:expr, $src:literal, $dest:expr, $vars:expr, $opts:expr $(,)?) => {
        $crate::__private::template(
            $ctx,
            ::core::concat!(::core::env!("CARGO_PKG_NAME"), ":", $src),
            ::core::include_str!(::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/", $src)),
            $dest,
            $vars,
            $opts,
        )
    };
}

/// Fill in `text`, built in from the file `from`, and write it to `dest`.
/// What [`template!`](crate::template!) runs.
///
/// # Errors
///
/// If `text` cannot be filled in, or for the reasons [`file`](crate::file) gives.
pub async fn template<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    from: &str,
    text: &str,
    dest: &str,
    vars: &TemplateVars,
    opts: FileOpts,
) -> Result<FileOutcome> {
    let contents = render(text, vars).with_context(|| format!("filling in {from:?}"))?;
    let step = FileStep {
        path: dest.to_owned(),
        state: FileState::Contents(contents.into_bytes()),
        opts,
    };
    ctx.step(Labeled::new("template", from, step)).await
}

#[cfg(test)]
mod tests {
    use super::{TemplateVars, render};

    #[test]
    fn fills_in_placeholders_and_braces() {
        let vars = TemplateVars::new().set("port", 22).set("user", "root");
        let text = render("Port {port}\n{{ {user} }}\n", &vars).unwrap();
        assert_eq!(text, "Port 22\n{ root }\n");
    }

    #[test]
    fn takes_secrets() {
        let password = dejavu::Secret::new("papaya-1");
        let vars = TemplateVars::new().set("owned", password.clone()).set("borrowed", &password);
        let text = render("{owned} {borrowed}", &vars).unwrap();
        assert_eq!(text, "papaya-1 papaya-1", "the host gets the real text");
        assert_eq!(dejavu::mask(&text), "******** ********", "the log does not");
    }

    #[test]
    fn rejects_unknown_and_unclosed() {
        let vars = TemplateVars::new();
        assert!(render("{missing}", &vars).is_err(), "unknown name");
        assert!(render("{open", &vars).is_err(), "unclosed brace");
        assert!(render("close}", &vars).is_err(), "lone closing brace");
    }

    #[test]
    fn macro_takes_names_and_values() {
        let port = 22;
        let vars = crate::vars! { port, host = "a" };
        assert_eq!(vars.get("port"), Some("22"));
        assert_eq!(vars.get("host"), Some("a"));
    }
}

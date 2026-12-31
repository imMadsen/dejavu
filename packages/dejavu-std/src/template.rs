use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail};
use dejavu::{JobContext, TextValue};

use crate::copy::Labeled;
use crate::file::{FileOpts, FileOutcome};

/// A text with placeholders, and the values that fill them in.
///
/// Each `{name}` in the text becomes the value [set](Self::set) for `name`.
/// Write `{{` and `}}` for literal braces.
///
/// Rust's `include_str!` builds a file into the program. Its path is relative
/// to the `.rs` file it is written in, and a missing file fails to compile:
///
/// ```ignore
/// let config = Template::new(include_str!("../templates/sshd_config")).set("port", 22);
/// template(ctx, config, "/etc/ssh/sshd_config", FileOpts::default()).await?;
/// ```
#[derive(Clone)]
pub struct Template<'a> {
    text: &'a str,
    values: BTreeMap<String, String>,
}

impl<'a> Template<'a> {
    /// The template `text`, without any values yet.
    #[must_use]
    pub const fn new(text: &'a str) -> Self {
        Self {
            text,
            values: BTreeMap::new(),
        }
    }

    /// Fill in `{name}` with `value`, in place of any value it had: anything
    /// that implements `Display`, or a [`Secret`](dejavu::Secret), which is
    /// masked in the log.
    #[must_use]
    #[expect(clippy::needless_pass_by_value, reason = "so numbers and texts can be written without a `&`")]
    pub fn set<TValue: TextValue>(mut self, name: &str, value: TValue) -> Self {
        self.values.insert(name.to_owned(), value.to_text());
        self
    }

    /// The text, filled in.
    ///
    /// # Errors
    ///
    /// If a placeholder has no value, a `{` is not closed, or a `}` stands alone.
    pub fn render(&self) -> Result<String> {
        render(self.text, &self.values)
    }
}

/// Fill in `text`: each `{name}` becomes the value of `name` in `values`. Write
/// `{{` and `}}` for literal braces.
///
/// # Errors
///
/// If a placeholder names no value in `values`, a `{` is not closed, or a `}`
/// stands alone.
fn render(text: &str, values: &BTreeMap<String, String>) -> Result<String> {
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
                let value = values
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

/// Fill in `template` and write it to `dest` on the job's host, with the
/// owner and permissions of `opts`. Only what differs is changed.
///
/// # Errors
///
/// If the template cannot be filled in, or for the reasons
/// [`file`](crate::file()) gives.
pub async fn template(
    ctx: &mut JobContext<'_>,
    template: Template<'_>,
    dest: &str,
    opts: FileOpts<'_>,
) -> Result<FileOutcome> {
    let contents = template
        .render()
        .with_context(|| format!("filling in the template for {dest:?}"))?;
    ctx.step(Labeled::new("template", dest, contents.into_bytes(), opts)).await
}

#[cfg(test)]
mod tests {
    use dejavu::Secret;

    use super::Template;

    #[test]
    fn fills_in_placeholders_and_braces() {
        let text = Template::new("Port {port}\n{{ {user} }}\n").set("port", 22).set("user", "root");
        assert_eq!(text.render().unwrap(), "Port 22\n{ root }\n");
    }

    #[test]
    fn takes_secrets() {
        let password = Secret::new("papaya-1");
        let text = Template::new("{owned} {borrowed}").set("borrowed", &password).set("owned", password);
        let text = text.render().unwrap();
        assert_eq!(text, "papaya-1 papaya-1", "the host gets the real text");
        assert_eq!(dejavu::mask(&text), "******** ********", "the log does not");
    }

    #[test]
    fn rejects_unknown_and_unclosed() {
        assert!(Template::new("{missing}").render().is_err(), "unknown name");
        assert!(Template::new("{open").render().is_err(), "unclosed brace");
        assert!(Template::new("close}").render().is_err(), "lone closing brace");
    }
}

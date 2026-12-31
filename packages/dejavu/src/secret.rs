//! Secrets, and masking them in everything a run logs.

use std::borrow::Cow;
use std::fmt::{self, Debug, Display};
use std::sync::{PoisonError, RwLock};

use anyhow::{Error, Result, anyhow};

use crate::command::{HostCommand, HostCommandOutput};
use crate::config::FromArg;

/// What the log shows in place of a secret.
pub const MASK: &str = "********";

/// Every text to mask, longest first, so a secret that is part of another
/// does not leave the rest of it readable. It is kept for the whole program
/// rather than for one run, so a secret stays masked wherever it goes.
static MASKED: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// A text that must not be seen, such as a password.
///
/// From when it is made, dejavu shows `********` wherever its exact text
/// would appear: in summaries, diffs, commands, their output, errors, and
/// what jobs print. As a config field it is asked for without showing what
/// is typed, and `show-config` does not show it.
///
/// It cannot be formatted by accident; [`Self::reveal`] gives the text:
///
/// ```compile_fail
/// let password = dejavu::Secret::new("hunter2");
/// println!("{password}");
/// ```
///
/// Text made from it in a way that changes it, such as escaping it, is not
/// the same text any more. Make it with [`Self::map`], so it is masked too.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    text: String,
}

impl Secret {
    /// `text` as a secret.
    #[must_use]
    pub fn new(text: &str) -> Self {
        remember(text);
        Self { text: text.to_owned() }
    }

    /// The secret itself. It stays masked in the log, unless you change it.
    #[must_use]
    pub fn reveal(&self) -> &str {
        &self.text
    }

    /// A secret made from this one, such as
    /// `password.map(|text| text.replace('\'', "''"))` to escape it for SQL.
    #[must_use]
    pub fn map<TChange: FnOnce(&str) -> String>(&self, change: TChange) -> Self {
        Self::new(&change(&self.text))
    }
}

/// Always `********`.
impl Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

/// Any text.
impl FromArg for Secret {
    fn from_arg(text: &str) -> Result<Self> {
        Ok(Self::new(text))
    }
}

/// A value that can be put into a text such as a template: anything that
/// implements [`Display`], or a [`Secret`], which is then masked in the log.
pub trait TextValue {
    /// The value as text.
    fn to_text(&self) -> String;
}

impl<TValue: Display + ?Sized> TextValue for TValue {
    fn to_text(&self) -> String {
        self.to_string()
    }
}

impl TextValue for Secret {
    fn to_text(&self) -> String {
        self.text.clone()
    }
}

impl TextValue for &Secret {
    fn to_text(&self) -> String {
        self.text.clone()
    }
}

/// Mask `text` from now on, also as [`quote`](crate::quote) and `{:?}` write it.
fn remember(text: &str) {
    if text.is_empty() {
        return;
    }
    let quoted = text.replace('\'', r"'\''");
    let forms = [debug_form(text), debug_form(&quoted), text.to_owned(), quoted];
    let mut masked = MASKED.write().unwrap_or_else(PoisonError::into_inner);
    for form in forms {
        if !masked.contains(&form) {
            masked.push(form);
        }
    }
    masked.sort_by_key(|form| std::cmp::Reverse(form.len()));
}

/// `text` as `{:?}` writes it, without the quotes around it.
fn debug_form(text: &str) -> String {
    let debug = format!("{text:?}");
    let inner = debug.strip_prefix('"').and_then(|inner| inner.strip_suffix('"'));
    inner.map(str::to_owned).unwrap_or(debug)
}

/// `text` with every [`Secret`] in it replaced by `********`.
#[must_use]
pub fn mask(text: &str) -> Cow<'_, str> {
    let masked = MASKED.read().unwrap_or_else(PoisonError::into_inner);
    let mut result = Cow::Borrowed(text);
    for secret in masked.iter() {
        if result.contains(secret.as_str()) {
            result = Cow::Owned(result.replace(secret.as_str(), MASK));
        }
    }
    drop(masked);
    result
}

/// Whether `text` has a [`Secret`] in it.
#[must_use]
pub fn has_secret(text: &str) -> bool {
    let masked = MASKED.read().unwrap_or_else(PoisonError::into_inner);
    masked.iter().any(|secret| text.contains(secret.as_str()))
}

fn mask_bytes(bytes: &[u8]) -> Vec<u8> {
    match mask(&String::from_utf8_lossy(bytes)) {
        Cow::Owned(text) => text.into_bytes(),
        Cow::Borrowed(_) => bytes.to_vec(),
    }
}

/// `output` with every secret in it masked.
pub fn mask_output(output: &HostCommandOutput) -> HostCommandOutput {
    HostCommandOutput {
        status: output.status.clone(),
        stdout: mask_bytes(&output.stdout),
        stderr: mask_bytes(&output.stderr),
    }
}

/// `command`, only to show, with every secret in it masked.
pub fn mask_command(command: &HostCommand) -> HostCommand {
    match mask(&command.to_string()) {
        Cow::Owned(text) => HostCommand::shell(&text),
        Cow::Borrowed(_) => command.clone(),
    }
}

/// `error` with every secret in its messages masked. One without secrets
/// stays as it is, so it can still be downcast.
pub fn mask_error(error: Error) -> Error {
    if !error.chain().any(|cause| has_secret(&cause.to_string())) {
        return error;
    }
    let mut messages: Vec<String> = error.chain().map(|cause| mask(&cause.to_string()).into_owned()).collect();
    let root = messages.pop().unwrap_or_default();
    messages.into_iter().rev().fold(anyhow!(root), Error::context)
}

#[cfg(test)]
mod tests {
    use anyhow::anyhow;

    use super::{Secret, has_secret, mask, mask_command, mask_error};
    use crate::command::HostCommand;
    use crate::job::Stopped;

    // Secrets are remembered for the whole program, so each test has its own.

    #[test]
    fn masks_a_secret_wherever_it_is() {
        let secret = Secret::new("tangerine-7");
        assert_eq!(mask("a tangerine-7 b tangerine-7"), "a ******** b ********");
        assert!(has_secret("x=tangerine-7"), "found inside a text");
        assert!(!has_secret("tangerine"), "only the whole secret counts");
        assert_eq!(format!("{secret:?}"), "********", "debug is masked");
        assert_eq!(secret.reveal(), "tangerine-7");
    }

    #[test]
    fn masks_what_is_made_from_a_secret() {
        let escaped = Secret::new("kum'quat-8").map(|text| text.replace('\'', "''"));
        assert_eq!(escaped.reveal(), "kum''quat-8");
        assert_eq!(mask("password 'kum''quat-8'"), "password '********'");
    }

    #[test]
    fn masks_quoted_and_debug_forms() {
        let secret = Secret::new("pome'lo \"9\"");
        let command = HostCommand::new("login").arg(&format!("--password={}", secret.reveal()));
        assert_eq!(mask_command(&command).to_string(), "login '--password=********'");
        assert_eq!(mask(&format!("{:?}", secret.reveal())), "\"********\"");
    }

    #[test]
    fn masks_the_longest_secret_first() {
        let _short = Secret::new("lime-10");
        let _long = Secret::new("lime-10-and-more");
        assert_eq!(mask("lime-10-and-more"), "********");
    }

    #[test]
    fn an_empty_secret_masks_nothing() {
        let _empty = Secret::new("");
        assert_eq!(mask("text"), "text");
    }

    #[test]
    fn masks_every_message_of_an_error() {
        let _secret = Secret::new("mandarin-11");
        let error = anyhow!("near mandarin-11").context("running mandarin-11").context("a step");
        assert_eq!(format!("{:#}", mask_error(error)), "a step: running ********: near ********");
        let stopped = mask_error(anyhow!(Stopped).context("a step"));
        assert!(stopped.downcast_ref::<Stopped>().is_some(), "an error without secrets is kept");
    }
}

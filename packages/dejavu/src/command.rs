use std::fmt::{self, Display};

/// A command to run on a host: a program with its arguments, or a shell
/// command line. Every word is quoted before it is sent, so nothing in an
/// argument is ever read by the shell.
#[derive(Clone)]
pub struct HostCommand {
    kind: CommandKind,
}

#[derive(Clone)]
enum CommandKind {
    Program(Vec<String>),
    Shell(String),
}

impl HostCommand {
    /// Run `program`. Add its arguments with [`Self::arg`].
    #[must_use]
    pub fn new(program: &str) -> Self {
        Self {
            kind: CommandKind::Program(vec![program.to_owned()]),
        }
    }

    /// Run the command line `line` with `sh -c`, so pipes, redirects and
    /// variables work. Quote anything put into it with [`quote`].
    #[must_use]
    pub fn shell(line: &str) -> Self {
        Self {
            kind: CommandKind::Shell(line.to_owned()),
        }
    }

    /// Add `arg` to the program's arguments. Does nothing to a shell command.
    #[must_use]
    pub fn arg(mut self, arg: &str) -> Self {
        if let CommandKind::Program(words) = &mut self.kind {
            words.push(arg.to_owned());
        }
        self
    }

    /// Add each of `args`, as [`Self::arg`] does.
    #[must_use]
    pub fn args(self, args: &[&str]) -> Self {
        args.iter().fold(self, |command, arg| command.arg(arg))
    }

    /// What the login shell of the host is sent.
    pub(crate) fn wire(&self) -> String {
        match &self.kind {
            CommandKind::Program(words) => join_words(words),
            CommandKind::Shell(line) => format!("sh -c {}", quote(line)),
        }
    }
}

/// A shell command line, as [`HostCommand::shell`] makes it.
impl From<&str> for HostCommand {
    fn from(line: &str) -> Self {
        Self::shell(line)
    }
}

/// A shell command line, as [`HostCommand::shell`] makes it.
impl From<&String> for HostCommand {
    fn from(line: &String) -> Self {
        Self::shell(line)
    }
}

impl Display for HostCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            CommandKind::Program(words) => f.write_str(&join_words(words)),
            CommandKind::Shell(line) => f.write_str(line),
        }
    }
}

fn join_words(words: &[String]) -> String {
    words.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ")
}

/// Quote `text` as one shell word, so the shell passes it on unchanged. Words
/// that need no quotes are left as they are.
#[must_use]
pub fn quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-./:=@%+,".contains(&byte));
    if plain {
        return text.to_owned();
    }
    // Inside single quotes nothing is special but the quote itself, so each '
    // ends the quote, adds an escaped quote and starts a new one.
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// How a command on a host ended.
#[derive(Clone, PartialEq, Eq)]
pub enum HostExitStatus {
    /// It exited with this status. Zero means success.
    Code(u32),
    /// It was killed by this signal, such as `TERM`.
    Signal(String),
}

impl HostExitStatus {
    /// Whether the command exited with status 0.
    #[must_use]
    pub const fn success(&self) -> bool {
        matches!(self, Self::Code(0))
    }
}

impl Display for HostExitStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Code(code) => write!(f, "exit status {code}"),
            Self::Signal(signal) => write!(f, "signal {signal}"),
        }
    }
}

/// What a command run on a host gave back.
pub struct HostCommandOutput {
    /// How it ended.
    pub status: HostExitStatus,
    /// Everything the command wrote to its stdout.
    pub stdout: Vec<u8>,
    /// Everything the command wrote to its stderr.
    pub stderr: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::{HostCommand, quote};

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(quote("/etc/motd"), "/etc/motd");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("a b"), "'a b'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn sends_programs_quoted_and_shell_lines_to_sh() {
        let program = HostCommand::new("rm").arg("--").arg("a; reboot");
        assert_eq!(program.wire(), "rm -- 'a; reboot'");
        assert_eq!(HostCommand::shell("echo $HOME").wire(), "sh -c 'echo $HOME'");
        assert_eq!(HostCommand::shell("echo $HOME").to_string(), "echo $HOME");
    }
}

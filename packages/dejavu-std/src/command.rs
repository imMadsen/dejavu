use anyhow::Result;
use dejavu::{HostCommand, HostExitStatus, JobContext, SshClient, Step, StepOutcome, quote};

use crate::{check_status, exec_with_input};

/// How [`command`] runs its command.
#[derive(Clone, Copy, Default)]
pub struct CommandOpts<'a> {
    /// Return the output when the command fails, instead of an error. Check
    /// [`CommandOutput::success`] then.
    pub allow_failure: bool,
    /// The directory to run the command in. Empty is the login user's home.
    pub chdir: &'a str,
    /// The run does not count the command as a change, as it only looks at
    /// the host. dejavu cannot check that it does.
    pub read_only: bool,
    /// What the command reads from its stdin, such as a password for `psql`.
    /// It is never logged, and unlike the command line, other users of the
    /// host cannot see it.
    pub stdin: &'a str,
    /// Keep the command's output, and the details of its error, out of the
    /// log. The command itself is still logged. Not needed for a
    /// [`Secret`](dejavu::Secret), which is masked by itself.
    pub no_log: bool,
}

/// What a command gave back. Its output is read as UTF-8, with anything else
/// replaced by U+FFFD.
#[derive(Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// How it ended.
    pub status: HostExitStatus,
    /// Everything the command wrote to its stdout.
    pub stdout: String,
    /// Everything the command wrote to its stderr.
    pub stderr: String,
}

impl CommandOutput {
    /// Whether the command exited with status 0.
    #[must_use]
    pub const fn success(&self) -> bool {
        self.status.success()
    }
}

/// A command. It counts as a change unless [`CommandOpts::read_only`] is set,
/// as there is no state to compare; step mode shows the command.
#[derive(Clone)]
pub struct CommandStep<'a> {
    /// The command.
    pub command: HostCommand,
    /// How to run it.
    pub opts: CommandOpts<'a>,
}

impl CommandStep<'_> {
    /// The command as the host gets it, with the `cd` of
    /// [`CommandOpts::chdir`] in front.
    fn full(&self) -> HostCommand {
        if self.opts.chdir.is_empty() {
            self.command.clone()
        } else {
            HostCommand::shell(&format!("cd {} && {}", quote(self.opts.chdir), self.command))
        }
    }
}

impl Step for CommandStep<'_> {
    type Output = CommandOutput;

    fn summary(&self) -> String {
        format!("$ {}", self.full())
    }

    fn no_log(&self) -> bool {
        self.opts.no_log
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<CommandOutput>> {
        let input = self.opts.stdin.as_bytes();
        let output = exec_with_input(client, &self.full(), input).await?;
        if !self.opts.allow_failure {
            check_status(&output, &format!("{:?}", self.command.to_string()))?;
        }
        Ok(StepOutcome {
            output: CommandOutput {
                status: output.status,
                stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            changed: !self.opts.read_only,
        })
    }
}

/// Look at the job's host with `program` and its `args`, such as
/// `check(ctx, "sshd", &["-t"])`, and return the output.
///
/// It must not change anything: the run does not count it as a change. Each
/// argument reaches the program as it is, so none needs quoting. For options
/// or a shell command line, use [`command`].
///
/// # Errors
///
/// If the SSH connection or the command fails.
pub async fn check(ctx: &mut JobContext<'_>, program: &str, args: &[&str]) -> Result<CommandOutput> {
    let opts = CommandOpts {
        read_only: true,
        ..CommandOpts::default()
    };
    command(ctx, HostCommand::new(program).args(args), opts).await
}

/// Change the job's host with `program` and its `args`, such as
/// `run(ctx, "systemctl", &["reload", "ssh"])`, and return the output.
///
/// It always counts as a change. Each argument reaches the program as it is,
/// so none needs quoting. For options or a shell command line, use [`command`].
///
/// # Errors
///
/// If the SSH connection or the command fails.
pub async fn run(ctx: &mut JobContext<'_>, program: &str, args: &[&str]) -> Result<CommandOutput> {
    command(ctx, HostCommand::new(program).args(args), CommandOpts::default()).await
}

/// Run a command on the job's host and return its output.
///
/// A text is a shell command line, so pipes, `&&` and variables work; put a
/// value into it with [`quote`]. A [`HostCommand`] is a program with its
/// arguments, which need no quoting.
///
/// ```ignore
/// command(ctx, "ps aux | wc -l", CommandOpts::default()).await?;
/// let make = HostCommand::new("make").args(&["install"]);
/// command(ctx, make, CommandOpts { chdir: "/srv/app", ..CommandOpts::default() }).await?;
/// ```
///
/// # Errors
///
/// If the SSH connection fails, or the command fails and
/// [`CommandOpts::allow_failure`] is not set.
pub async fn command<TCommand: Into<HostCommand>>(
    ctx: &mut JobContext<'_>,
    command: TCommand,
    opts: CommandOpts<'_>,
) -> Result<CommandOutput> {
    ctx
        .step(CommandStep {
            command: command.into(),
            opts,
        })
        .await
}

#[cfg(test)]
mod tests {
    use dejavu::{HostCommand, Step as _};

    use super::{CommandOpts, CommandStep};

    #[test]
    fn changes_directory_for_lines_and_programs() {
        let opts = CommandOpts {
            chdir: "/srv/my app",
            ..CommandOpts::default()
        };
        let line = CommandStep { command: "a | b".into(), opts };
        assert_eq!(line.summary(), "$ cd '/srv/my app' && a | b");
        let command = HostCommand::new("echo").args(&["a; b"]);
        assert_eq!(CommandStep { command: command.clone(), opts }.summary(), "$ cd '/srv/my app' && echo 'a; b'");
        let plain = CommandStep { command, opts: CommandOpts::default() };
        assert_eq!(plain.summary(), "$ echo 'a; b'");
    }
}

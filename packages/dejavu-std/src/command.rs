use anyhow::Result;
use dejavu::{HostCommand, HostExitStatus, JobContext, SshClient, Step, StepOutcome, quote};

use crate::{check, exec_with_input};

/// How [`command`] runs its command.
#[derive(Clone, Default)]
pub struct CommandOpts {
    /// Return the output when the command fails, instead of an error. Check
    /// [`CommandOutput::status`] then.
    pub allow_failure: bool,
    /// The directory to run the command in, instead of the login user's home.
    pub chdir: Option<String>,
    /// The command only looks at the host, such as a check, so the run does
    /// not count it as a change.
    pub read_only: bool,
    /// What the command reads from its stdin, such as a password for `psql`.
    /// It is never logged, and unlike the command line, other users of the
    /// host cannot see it.
    pub stdin: Option<String>,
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

/// A shell command, run with `sh -c`. It counts as a change unless
/// [`CommandOpts::read_only`] is set, as there is no state to compare; step
/// mode shows the command.
#[derive(Clone)]
pub struct CommandStep {
    /// The command line.
    pub cmd: String,
    /// How to run it.
    pub opts: CommandOpts,
}

impl CommandStep {
    /// The command line as the shell gets it, with the `cd` of
    /// [`CommandOpts::chdir`] in front.
    fn line(&self) -> String {
        self.opts.chdir.as_ref().map_or_else(
            || self.cmd.clone(),
            |dir| format!("cd {} && {}", quote(dir), self.cmd),
        )
    }
}

impl Step for CommandStep {
    type Output = CommandOutput;

    fn summary(&self) -> String {
        format!("$ {}", self.line())
    }

    fn no_log(&self) -> bool {
        self.opts.no_log
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<CommandOutput>> {
        let input = self.opts.stdin.as_deref().unwrap_or_default().as_bytes();
        let output = exec_with_input(client, &HostCommand::shell(&self.line()), input).await?;
        if !self.opts.allow_failure {
            check(&output, &format!("{:?}", self.cmd))?;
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

/// Run a shell command on the job's host and return its output.
///
/// # Errors
///
/// If the SSH connection fails, or the command fails and
/// [`CommandOpts::allow_failure`] is not set.
pub async fn command<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    cmd: &str,
    opts: CommandOpts,
) -> Result<CommandOutput> {
    ctx
        .step(CommandStep {
            cmd: cmd.to_owned(),
            opts,
        })
        .await
}

//! Ready-made steps for jobs, and the place to look when writing your own.
//!
//! Each of these runs a [`Step`](dejavu::Step) with
//! [`JobContext::step`](dejavu::JobContext::step) and returns an error instead of
//! panicking, so a job passes it on with `?`:
//!
//! ```ignore
//! let release = check(ctx, "uname", &["-r"]).await?;
//! run(ctx, "systemctl", &["reload", "ssh"]).await?;
//! let users = command(ctx, "getent passwd | wc -l", CommandOpts::default()).await?;
//! file(ctx, "/etc/motd", FileState::Contents("Welcome\n".into()), FileOpts::default()).await?;
//! file(ctx, "/etc/motd", FileState::Absent, FileOpts::default()).await?;
//! file(ctx, "/var/cache/app", FileState::DirectoryOnly(Vec::new()), FileOpts::default()).await?;
//! copy(ctx, include_bytes!("../files/nginx.conf"), "/etc/nginx/nginx.conf", FileOpts::default()).await?;
//! let config = Template::new(include_str!("../templates/sshd_config")).set("port", 22);
//! template(ctx, config, "/etc/ssh/sshd_config", FileOpts { mode: 0o644, ..FileOpts::default() }).await?;
//! ```
//!
//! Rust's `include_str!` and `include_bytes!` build a file into the program, so
//! a collection carries its own. The path is relative to the `.rs` file.
//!
//! [`check`] only looks at the host, and [`run`] changes it. [`command`] takes
//! options and shell command lines.
//!
//! A job can also ask whoever runs it, for an `Option` field of a config.
//! If an override set the field on this host, such as one in the inventory or
//! `-e AppConfig.name=Rasmus` on the command line, that value is used;
//! otherwise the run's [`QuestionHook`] asks the user, once per run for every
//! host that needs it:
//!
//! ```ignore
//! let name = prompt(ctx, "What is your name?", |c: &AppConfig| &c.name).await?;
//! let sure = confirm(ctx, "Restart the database?", |c: &AppConfig| &c.restart).await?;
//! let env = select(ctx, "Which environment?", &["staging", "production"], |c: &AppConfig| &c.env).await?;
//! ```
//!
//! It can also print a message, such as debug info, which is shown in the
//! run's log with the host's name:
//!
//! ```ignore
//! debug(ctx, &format!("{} has {cores} cores", ctx.host_name()));
//! ```
//!
//! Or wait a while, such as for a service to come back up:
//!
//! ```ignore
//! sleep(ctx, Duration::from_secs(5)).await?;
//! ```
//!
//! [`file()`], [`copy()`] and [`template()`] change the host only where it differs
//! from what was asked for, and their [`FileOutcome`] says whether they did.
//!
//! # Writing your own step
//!
//! 1. Make a type that holds what the step needs, like [`FileStep`].
//! 2. Implement [`Step`](dejavu::Step) for it. [`summary`](dejavu::Step::summary) is the line step mode
//!    shows, and [`apply`](dejavu::Step::apply) does the work.
//!    Its [`StepOutcome`](dejavu::StepOutcome) says whether the host changed, which
//!    the run's report counts.
//! 3. If the step changes state that can be shown as text, also implement
//!    [`preview`](dejavu::Step::preview): the state before and after, which step
//!    mode shows as a diff.
//! 4. Optionally add a function that runs it: `ctx.step(YourStep { .. }).await`.

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

mod command;
mod copy;
mod file;
mod print;
mod question;
mod sleep;
mod stat;
mod template;
mod write;

pub use command::{CommandOpts, CommandOutput, CommandStep, check, command, run};
pub use copy::copy;
pub use dejavu::quote;
pub use file::{FileOpts, FileOutcome, FileState, FileStep, file};
pub use print::{PrintHook, Printer, debug};
pub use question::{Answer, Answers, Question, QuestionHook, QuestionKind, confirm, prompt, select};
pub use sleep::sleep;
pub use template::{Template, template};

use anyhow::{Context as _, Result, ensure};
use dejavu::{HostCommand, HostCommandOutput, SshClient};

/// Run a command and return its output, whatever its exit status.
///
/// # Errors
///
/// If the SSH connection fails, for example because the host went away.
async fn exec(client: &SshClient, command: &HostCommand) -> Result<HostCommandOutput> {
    exec_with_input(client, command, &[]).await
}

/// As [`exec`], with `input` as the command's stdin.
async fn exec_with_input(client: &SshClient, command: &HostCommand, input: &[u8]) -> Result<HostCommandOutput> {
    client
        .exec_with_input(command, input)
        .await
        .with_context(|| format!("running {command} over SSH"))
}

/// Run a command, and fail with its stderr if it does not exit with status 0.
///
/// # Errors
///
/// If the SSH connection fails or the command exits with another status.
async fn exec_checked(client: &SshClient, command: &HostCommand, what: &str) -> Result<HostCommandOutput> {
    let output = exec(client, command).await?;
    check_status(&output, what)?;
    Ok(output)
}

/// Fail with the command's stderr if it did not exit with status 0.
fn check_status(output: &HostCommandOutput, what: &str) -> Result<()> {
    ensure!(
        output.status.success(),
        "{what} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// The file's contents on the host, or `None` if it cannot be read, such as
/// because it does not exist.
async fn read_file(client: &SshClient, path: &str) -> Result<Option<Vec<u8>>> {
    let output = exec(client, &HostCommand::new("cat").arg("--").arg(path)).await?;
    Ok(output.status.success().then_some(output.stdout))
}

/// As [`read_file`], but the log does not show the contents.
async fn read_file_unlogged(client: &SshClient, path: &str) -> Result<Option<Vec<u8>>> {
    let command = HostCommand::new("cat").arg("--").arg(path);
    let output = client
        .exec_unlogged(&command)
        .await
        .with_context(|| format!("running {command} over SSH"))?;
    Ok(output.status.success().then_some(output.stdout))
}

/// Write `contents` to the file at `path` on the host, replacing what was there.
/// The contents go over stdin, so they may be any size and need not be text.
async fn write_file(client: &SshClient, path: &str, contents: &[u8]) -> Result<()> {
    let command = HostCommand::shell(&format!("cat > {}", quote(path)));
    let output = exec_with_input(client, &command, contents).await?;
    check_status(&output, &format!("writing {path:?}"))
}

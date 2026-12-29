//! Commands that make sure a group or a user account exists.

use anyhow::{Result, ensure};
use dejavu::{HostCommand, HostCommandOutput, JobContext, SshClient, Step, StepOutcome, StepPreview};

/// How [`user`] sets up the account.
#[derive(Clone)]
pub struct UserOpts {
    /// The login shell.
    pub shell: String,
    /// Groups the user is in, besides those it is in already.
    pub groups: Vec<String>,
}

impl Default for UserOpts {
    fn default() -> Self {
        Self {
            shell: "/bin/bash".into(),
            groups: Vec::new(),
        }
    }
}

/// A user account as a host has it.
struct Account {
    shell: String,
    groups: Vec<String>,
}

impl Account {
    fn text(&self) -> String {
        format!("shell {}\ngroups {}\n", self.shell, self.groups.join(" "))
    }
}

async fn exec(client: &SshClient, command: HostCommand) -> Result<HostCommandOutput> {
    let output = client.exec(&command).await?;
    ensure!(
        output.status.success(),
        "{command} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output)
}

/// The account `name`, or `None` if the host has no such user.
async fn read_account(client: &SshClient, name: &str) -> Result<Option<Account>> {
    let entry = client.exec(&HostCommand::new("getent").arg("passwd").arg(name)).await?;
    if !entry.status.success() {
        return Ok(None);
    }
    let entry = String::from_utf8_lossy(&entry.stdout).trim().to_owned();
    let shell = entry.rsplit(':').next().unwrap_or_default().to_owned();
    let groups = exec(client, HostCommand::new("id").arg("-nG").arg(name)).await?;
    let mut groups: Vec<String> = String::from_utf8_lossy(&groups.stdout).split_whitespace().map(str::to_owned).collect();
    groups.sort();
    Ok(Some(Account { shell, groups }))
}

/// Make sure the user account `name` exists with the shell and groups of `opts`.
pub struct UserStep {
    /// The user's name.
    pub name: String,
    /// Its shell and groups.
    pub opts: UserOpts,
}

impl UserStep {
    fn wanted(&self, account: Option<&Account>) -> Account {
        let mut groups = account.map_or_else(|| vec![self.name.clone()], |account| account.groups.clone());
        for group in &self.opts.groups {
            if !groups.contains(group) {
                groups.push(group.clone());
            }
        }
        groups.sort();
        Account {
            shell: self.opts.shell.clone(),
            groups,
        }
    }
}

impl Step for UserStep {
    type Output = bool;

    fn summary(&self) -> String {
        if self.opts.groups.is_empty() {
            format!("user {} (shell {})", self.name, self.opts.shell)
        } else {
            format!("user {} (shell {}, groups {})", self.name, self.opts.shell, self.opts.groups.join(","))
        }
    }

    async fn preview(&self, client: &SshClient) -> Result<Option<StepPreview>> {
        let account = read_account(client, &self.name).await?;
        Ok(Some(StepPreview {
            before: account.as_ref().map(Account::text),
            after: Some(self.wanted(account.as_ref()).text()),
        }))
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<bool>> {
        let Some(account) = read_account(client, &self.name).await? else {
            let mut add = HostCommand::new("useradd").arg("--create-home").arg("--shell").arg(&self.opts.shell);
            if !self.opts.groups.is_empty() {
                add = add.arg("--groups").arg(&self.opts.groups.join(","));
            }
            exec(client, add.arg("--").arg(&self.name)).await?;
            return Ok(StepOutcome { output: true, changed: true });
        };
        let new_shell = account.shell != self.opts.shell;
        if new_shell {
            exec(client, HostCommand::new("usermod").arg("--shell").arg(&self.opts.shell).arg("--").arg(&self.name)).await?;
        }
        let missing: Vec<&str> = self
            .opts
            .groups
            .iter()
            .filter(|group| !account.groups.contains(group))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            let add = HostCommand::new("usermod").arg("--append").arg("--groups").arg(&missing.join(","));
            exec(client, add.arg("--").arg(&self.name)).await?;
        }
        let changed = new_shell || !missing.is_empty();
        Ok(StepOutcome { output: changed, changed })
    }
}

/// Make sure the group `name` exists.
pub struct GroupStep {
    /// The group's name.
    pub name: String,
}

impl Step for GroupStep {
    type Output = bool;

    fn summary(&self) -> String {
        format!("group {}", self.name)
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<bool>> {
        let entry = client.exec(&HostCommand::new("getent").arg("group").arg(&self.name)).await?;
        if entry.status.success() {
            return Ok(StepOutcome { output: false, changed: false });
        }
        exec(client, HostCommand::new("groupadd").arg("--").arg(&self.name)).await?;
        Ok(StepOutcome { output: true, changed: true })
    }
}

/// Make sure the user account `name` exists, with the shell and at least the
/// groups of `opts`. Gives whether it changed. It never removes a group.
///
/// # Errors
///
/// If the SSH connection fails, or `useradd` or `usermod` fails, such as for
/// a group that does not exist.
pub async fn user<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, name: &str, opts: UserOpts) -> Result<bool> {
    ctx.step(UserStep { name: name.to_owned(), opts }).await
}

/// Make sure the group `name` exists. Gives whether it was created.
///
/// # Errors
///
/// If the SSH connection fails, or `groupadd` fails.
pub async fn group<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, name: &str) -> Result<bool> {
    ctx.step(GroupStep { name: name.to_owned() }).await
}

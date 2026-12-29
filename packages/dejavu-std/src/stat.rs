use anyhow::{Context as _, Result, bail};
use dejavu::{HostCommand, SshClient};

use crate::{exec, exec_checked};

/// What kind of thing a path names, and its owner and permissions.
pub struct Meta {
    pub kind: Kind,
    pub mode: u32,
    pub owner: String,
    pub group: String,
}

#[derive(PartialEq, Eq)]
pub enum Kind {
    File,
    Directory,
    Other(String),
}

/// The names of what is in the directory `path` on the host, hidden ones
/// included, sorted.
pub async fn entries(client: &SshClient, path: &str) -> Result<Vec<String>> {
    let what = format!("listing the directory {path:?}");
    let command = HostCommand::new("ls").arg("-A").arg("--").arg(path);
    let output = exec_checked(client, &command, &what).await?;
    let mut names: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    names.sort();
    Ok(names)
}

/// What is at `path` on the host, following symbolic links, or `None` if
/// nothing is.
pub async fn stat(client: &SshClient, path: &str) -> Result<Option<Meta>> {
    let command = HostCommand::new("stat")
        .arg("-L")
        .arg("-c")
        .arg("%a|%U|%G|%F")
        .arg("--")
        .arg(path);
    let output = exec(client, &command).await?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = text.trim_end().splitn(4, '|');
    let (Some(mode), Some(owner), Some(group), Some(kind)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        bail!("cannot read the output of stat for {path:?}: {text:?}");
    };
    Ok(Some(Meta {
        kind: match kind {
            "regular file" | "regular empty file" => Kind::File,
            "directory" => Kind::Directory,
            other => Kind::Other(other.to_owned()),
        },
        mode: u32::from_str_radix(mode, 8)
            .with_context(|| format!("stat gave {path:?} the mode {mode:?}"))?,
        owner: owner.to_owned(),
        group: group.to_owned(),
    }))
}

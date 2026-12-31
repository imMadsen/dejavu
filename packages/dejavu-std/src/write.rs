use anyhow::{Context as _, Result};
use dejavu::{HostCommand, SshClient, quote};

use crate::file::FileOpts;
use crate::stat::{Meta, stat};
use crate::{exec, exec_checked, write_file};

/// Change the owner and permissions of `path` to those of `opts`. Gives
/// whether anything changed.
pub async fn apply_opts(client: &SshClient, path: &str, opts: &FileOpts, meta: &Meta) -> Result<bool> {
    let owner = opts.owner.as_ref().filter(|owner| **owner != meta.owner);
    let group = opts.group.as_ref().filter(|group| **group != meta.group);
    let mode_differs = opts.mode.is_some_and(|mode| mode != meta.mode);
    if let Some(owner) = owner {
        let command = HostCommand::new("chown").arg("--").arg(owner).arg(path);
        exec_checked(client, &command, &format!("changing the owner of {path:?}")).await?;
    }
    if let Some(group) = group {
        let command = HostCommand::new("chgrp").arg("--").arg(group).arg(path);
        exec_checked(client, &command, &format!("changing the group of {path:?}")).await?;
    }
    let ownership_changed = owner.is_some() || group.is_some();
    // Also after chown or chgrp, which may clear the setuid and setgid bits.
    if let Some(mode) = opts.mode
        && (mode_differs || ownership_changed)
    {
        let command = HostCommand::new("chmod").arg("--").arg(&format!("{mode:o}")).arg(path);
        exec_checked(client, &command, &format!("changing the mode of {path:?}")).await?;
    }
    Ok(ownership_changed || mode_differs)
}

/// Replace the file at `path` with `contents` in one move, so it is never
/// seen half-written. The new file is made beside it, given its owner and
/// permissions (those of `opts`, else those of `existing`), and validated
/// first. A link is followed: the file it points to is replaced.
pub async fn replace_file(
    client: &SshClient,
    path: &str,
    contents: &[u8],
    opts: &FileOpts,
    existing: Option<&Meta>,
) -> Result<()> {
    let target = match existing {
        Some(_) => real_path(client, path).await?,
        None => path.to_owned(),
    };
    let temp = make_temp(client, &target).await?;
    let Err(err) = fill_and_move(client, &temp, &target, contents, opts, existing).await else {
        return Ok(());
    };
    let removing = exec(client, &HostCommand::new("rm").arg("-f").arg("--").arg(&temp)).await;
    Err(match removing {
        Ok(output) if output.status.success() => err,
        _ => err.context(format!("{temp:?} could not be removed")),
    })
}

async fn fill_and_move(
    client: &SshClient,
    temp: &str,
    target: &str,
    contents: &[u8],
    opts: &FileOpts,
    existing: Option<&Meta>,
) -> Result<()> {
    write_file(client, temp, contents).await?;
    let meta = stat(client, temp)
        .await?
        .with_context(|| format!("{temp:?} is gone after it was made"))?;
    let mode = match opts.mode.or_else(|| existing.map(|meta| meta.mode)) {
        Some(mode) => mode,
        None => default_mode(client).await?,
    };
    let wanted = FileOpts {
        mode: Some(mode),
        owner: opts.owner.clone().or_else(|| existing.map(|meta| meta.owner.clone())),
        group: opts.group.clone().or_else(|| existing.map(|meta| meta.group.clone())),
        validate: None,
        no_log: opts.no_log,
    };
    apply_opts(client, temp, &wanted, &meta).await?;
    if let Some(validate) = &opts.validate {
        let command = HostCommand::shell(&validate.replace("%s", &quote(temp)));
        let what = format!("validating the new {target:?} with {validate:?}");
        exec_checked(client, &command, &what).await?;
    }
    let command = HostCommand::new("mv").arg("-f").arg("--").arg(temp).arg(target);
    exec_checked(client, &command, &format!("moving the new {target:?} into place")).await?;
    Ok(())
}

/// A new, empty file beside `target`, readable only by its owner.
async fn make_temp(client: &SshClient, target: &str) -> Result<String> {
    let template = target.rsplit_once('/').map_or_else(
        || format!(".{target}.dejavu.XXXXXX"),
        |(dir, name)| format!("{dir}/.{name}.dejavu.XXXXXX"),
    );
    let command = HostCommand::new("mktemp").arg("--").arg(&template);
    let output = exec_checked(client, &command, &format!("making a file beside {target:?}")).await?;
    Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_owned())
}

/// `path` with every link resolved.
async fn real_path(client: &SshClient, path: &str) -> Result<String> {
    let command = HostCommand::new("readlink").arg("-f").arg("--").arg(path);
    let output = exec_checked(client, &command, &format!("resolving {path:?}")).await?;
    Ok(String::from_utf8_lossy(&output.stdout).trim_end().to_owned())
}

/// The mode the host gives a new file: 0666 without the bits of its umask.
async fn default_mode(client: &SshClient) -> Result<u32> {
    let output = exec_checked(client, &HostCommand::shell("umask"), "reading the umask").await?;
    let text = String::from_utf8_lossy(&output.stdout);
    let umask = u32::from_str_radix(text.trim(), 8).with_context(|| format!("umask gave {text:?}"))?;
    Ok(0o666 & !umask)
}

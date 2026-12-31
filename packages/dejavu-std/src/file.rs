use anyhow::{Context as _, Result, bail};
use dejavu::{HostCommand, JobContext, SshClient, Step, StepOutcome, StepPreview, has_secret};

use crate::stat::{Kind, Meta, entries, stat};
use crate::write::{Access, replace_file, set_access};
use crate::{exec_checked, read_file, read_file_unlogged};

/// Shown for what a file held before, when it is to hold a secret.
const HIDDEN: &str = "(the old contents are hidden, as they may hold an old secret)\n";

/// What [`file()`] makes of a path on the host.
#[derive(Clone, PartialEq, Eq)]
pub enum FileState {
    /// Nothing is there. A directory is deleted with everything in it.
    Absent,
    /// A file is there. If there was none, it is created empty; if there was
    /// one, its contents are left alone.
    Present,
    /// A directory is there, created with its parents if needed.
    Directory,
    /// A directory is there, created with its parents if needed, holding
    /// nothing but these names: everything else in it is deleted,
    /// subdirectories included. The named entries are left as they are.
    /// `DirectoryOnly(Vec::new())` empties it.
    DirectoryOnly(Vec<String>),
    /// A file with exactly these contents is there, text or not. It is
    /// replaced in one move, so it is never seen half-written.
    /// `FileState::Contents("text".into())` makes one from a string.
    Contents(Vec<u8>),
}

/// The owner and permissions of a file or directory.
///
/// Set only what you care about, and leave the rest to the default:
///
/// ```
/// use dejavu_std::FileOpts;
///
/// let sudoers = FileOpts {
///     owner: "root",
///     group: "root",
///     mode: 0o440,
///     validate: "visudo -cqf %s",
///     ..FileOpts::default()
/// };
/// ```
///
/// An owner, group or mode left out stays as it is for something that exists.
/// Something new belongs to the user of the SSH login, with the mode the host
/// gives new files. An empty text or a mode of `0` is the same as leaving it
/// out, so check a value that comes from a config.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct FileOpts<'a> {
    /// The permission bits, such as `0o644`.
    pub mode: u32,
    /// The owning user, by name or id.
    pub owner: &'a str,
    /// The owning group, by name or id.
    pub group: &'a str,
    /// A shell command that checks new contents before they replace the
    /// file, such as `sshd -t -f %s`: `%s` is the path of the new file. If it
    /// fails, the file is left as it was. For files that can lock you out or
    /// break the host. Only for [`FileState::Contents`].
    pub validate: &'a str,
    /// Keep the contents, old and new, out of the log, and show no diff. For
    /// contents dejavu cannot tell are secret, such as a file of passwords;
    /// a [`Secret`](dejavu::Secret) in them is masked by itself.
    pub no_log: bool,
}

/// Whether a file step changed its host.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileOutcome {
    /// The host was already as asked, so nothing was done.
    Unchanged,
    /// The host was changed.
    Changed,
}

impl FileOutcome {
    /// Whether the host was changed.
    #[must_use]
    pub const fn changed(self) -> bool {
        matches!(self, Self::Changed)
    }
}

/// Make a path on the host match a [`FileState`] and [`FileOpts`], changing
/// only what differs.
///
/// Step mode shows a diff of the file's contents; a change of only the owner
/// or permissions is not in the diff, but still counts.
#[derive(Clone)]
pub struct FileStep<'a> {
    /// The path on the host.
    pub path: String,
    /// What should be there.
    pub state: FileState,
    /// Its owner and permissions. Not used for [`FileState::Absent`].
    pub opts: FileOpts<'a>,
}

impl FileStep<'_> {
    /// Make the path's kind match the state, for every state but
    /// [`FileState::Contents`]. Gives whether anything changed.
    async fn apply_kind(&self, client: &SshClient, meta: Option<&Meta>) -> Result<bool> {
        let path = self.path.as_str();
        let (what, command) = match (&self.state, meta.map(|meta| &meta.kind)) {
            (FileState::Absent, None)
            | (FileState::Present, Some(Kind::File))
            | (FileState::Directory, Some(Kind::Directory)) => return Ok(false),
            (FileState::DirectoryOnly(keep), Some(Kind::Directory)) => {
                return self.remove_others(client, keep).await;
            }
            (FileState::Absent, Some(_)) => ("deleting", HostCommand::new("rm").arg("-rf")),
            (FileState::Present, None) => ("creating", HostCommand::new("touch")),
            (FileState::Directory | FileState::DirectoryOnly(_), None) => {
                ("creating the directory", HostCommand::new("mkdir").arg("-p"))
            }
            (FileState::Contents(_), _) => bail!("contents are written by replace_file"),
            (FileState::Present, Some(Kind::Directory)) => bail!("{path:?} is a directory, not a file"),
            (FileState::Directory | FileState::DirectoryOnly(_), Some(Kind::File)) => {
                bail!("{path:?} is a file, not a directory")
            }
            (
                FileState::Present | FileState::Directory | FileState::DirectoryOnly(_),
                Some(Kind::Other(other)),
            ) => bail!("{path:?} is a {other}"),
        };
        exec_checked(client, &command.arg("--").arg(path), &format!("{what} {path:?}")).await?;
        Ok(true)
    }

    /// Delete everything in the directory but `keep`. Gives whether anything was.
    async fn remove_others(&self, client: &SshClient, keep: &[String]) -> Result<bool> {
        let others: Vec<String> = entries(client, &self.path)
            .await?
            .into_iter()
            .filter(|name| !keep.contains(name))
            .collect();
        if others.is_empty() {
            return Ok(false);
        }
        let command = others.iter().fold(HostCommand::new("rm").arg("-rf").arg("--"), |command, name| {
            command.arg(&format!("{}/{name}", self.path))
        });
        let what = format!("emptying the directory {:?}", self.path);
        exec_checked(client, &command, &what).await?;
        Ok(true)
    }

    /// Write the contents if they differ, else only fix the owner and mode.
    async fn apply_contents(&self, client: &SshClient, contents: &[u8], meta: Option<&Meta>) -> Result<bool> {
        match meta {
            Some(meta) if meta.kind == Kind::Directory => bail!("{:?} is a directory, not a file", self.path),
            Some(Meta { kind: Kind::Other(other), .. }) => bail!("{:?} is a {other}", self.path),
            Some(meta) if self.read(client).await?.as_deref() == Some(contents) => {
                set_access(client, &self.path, &Access::of(&self.opts), meta).await
            }
            _ => {
                replace_file(client, &self.path, contents, &self.opts, meta).await?;
                Ok(true)
            }
        }
    }

    /// Whether the contents to write have a [`Secret`](dejavu::Secret) in them.
    fn has_secret(&self) -> bool {
        matches!(&self.state, FileState::Contents(contents) if has_secret(&String::from_utf8_lossy(contents)))
    }

    /// The file's contents on the host, kept out of the log if a secret is
    /// to be written: they may hold an old one.
    async fn read(&self, client: &SshClient) -> Result<Option<Vec<u8>>> {
        if self.has_secret() {
            read_file_unlogged(client, &self.path).await
        } else {
            read_file(client, &self.path).await
        }
    }

    /// What is at the path, as text to diff.
    async fn describe_current(&self, client: &SshClient, meta: &Meta) -> Result<String> {
        Ok(match (&self.state, &meta.kind) {
            (FileState::Absent | FileState::Contents(_), Kind::File) => {
                let contents = self.read(client).await?.unwrap_or_default();
                let unchanged = matches!(&self.state, FileState::Contents(wanted) if *wanted == contents);
                if self.has_secret() && !unchanged {
                    // It may hold an old password, which nothing masks.
                    HIDDEN.to_owned()
                } else {
                    String::from_utf8_lossy(&contents).into_owned()
                }
            }
            (FileState::DirectoryOnly(_), Kind::Directory) => listing(&entries(client, &self.path).await?),
            (_, Kind::File) => "file\n".to_owned(),
            (_, Kind::Directory) => "directory\n".to_owned(),
            (_, Kind::Other(other)) => format!("{other}\n"),
        })
    }
}

/// `directory`, then the names, one a line.
fn listing(names: &[String]) -> String {
    let mut text = "directory\n".to_owned();
    for name in names {
        text.push_str(name);
        text.push('\n');
    }
    text
}

impl Step for FileStep<'_> {
    type Output = FileOutcome;

    fn summary(&self) -> String {
        let state = match &self.state {
            FileState::Absent => "absent".to_owned(),
            FileState::Present => "present".to_owned(),
            FileState::Directory => "directory".to_owned(),
            FileState::DirectoryOnly(keep) if keep.is_empty() => "empty".to_owned(),
            FileState::DirectoryOnly(keep) => format!("only {}", keep.join(" ")),
            FileState::Contents(_) => "contents".to_owned(),
        };
        let mut parts = vec![state];
        if self.state != FileState::Absent {
            parts.extend(opts_text(&self.opts));
        }
        format!("file {} ({})", self.path, parts.join(", "))
    }

    fn no_log(&self) -> bool {
        self.opts.no_log
    }

    /// Text contents, or the kind of thing at the path when there are none to
    /// compare; for [`FileState::DirectoryOnly`], also what is in it. `None`
    /// for binary contents, which cannot be shown.
    async fn preview(&self, client: &SshClient) -> Result<Option<StepPreview>> {
        if let FileState::Contents(contents) = &self.state
            && std::str::from_utf8(contents).is_err()
        {
            return Ok(None);
        }
        let meta = stat(client, &self.path).await?;
        let before = match &meta {
            Some(meta) => Some(self.describe_current(client, meta).await?),
            None => None,
        };
        let after = match &self.state {
            FileState::Absent => None,
            FileState::Present => Some("file\n".to_owned()),
            FileState::Directory => Some("directory\n".to_owned()),
            FileState::DirectoryOnly(keep) => {
                let existing = match &meta {
                    Some(meta) if meta.kind == Kind::Directory => entries(client, &self.path).await?,
                    _ => Vec::new(),
                };
                let kept: Vec<String> = existing.into_iter().filter(|name| keep.contains(name)).collect();
                Some(listing(&kept))
            }
            FileState::Contents(contents) => Some(String::from_utf8_lossy(contents).into_owned()),
        };
        Ok(Some(StepPreview { before, after }))
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<FileOutcome>> {
        let before = stat(client, &self.path).await?;
        let changed = match &self.state {
            FileState::Contents(contents) => self.apply_contents(client, contents, before.as_ref()).await?,
            FileState::Absent => self.apply_kind(client, before.as_ref()).await?,
            FileState::Present | FileState::Directory | FileState::DirectoryOnly(_) => {
                let made = self.apply_kind(client, before.as_ref()).await?;
                let after = if made { stat(client, &self.path).await? } else { before };
                let meta = after.with_context(|| format!("{:?} is gone after it was made", self.path))?;
                set_access(client, &self.path, &Access::of(&self.opts), &meta).await? || made
            }
        };
        let output = if changed { FileOutcome::Changed } else { FileOutcome::Unchanged };
        Ok(StepOutcome { output, changed })
    }
}

/// The options that are set, for a step's summary, such as `mode=0644, owner=root`.
pub fn opts_text(opts: &FileOpts<'_>) -> Vec<String> {
    let mut parts = Vec::new();
    if opts.mode != 0 {
        parts.push(format!("mode={:04o}", opts.mode));
    }
    for (name, value) in [("owner", opts.owner), ("group", opts.group), ("validate", opts.validate)] {
        if !value.is_empty() {
            parts.push(format!("{name}={value}"));
        }
    }
    if opts.no_log {
        parts.push("no log".to_owned());
    }
    parts
}

/// Make `path` on the job's host what `state` says, with the owner and
/// permissions of `opts`. Only what differs is changed.
///
/// # Errors
///
/// If the SSH connection fails, something else is in the way (such as a
/// directory where a file should be), validation fails, or the change fails,
/// for example because the parent directory of a file does not exist.
pub async fn file(
    ctx: &mut JobContext<'_>,
    path: &str,
    state: FileState,
    opts: FileOpts<'_>,
) -> Result<FileOutcome> {
    ctx
        .step(FileStep {
            path: path.to_owned(),
            state,
            opts,
        })
        .await
}

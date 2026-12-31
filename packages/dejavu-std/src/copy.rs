use anyhow::Result;
use dejavu::{JobContext, SshClient, Step, StepOutcome, StepPreview};

use crate::file::{FileOpts, FileOutcome, FileState, FileStep, opts_text};

/// A [`FileStep`] that writes contents, shown as what made them, such as
/// `template /etc/motd`.
pub struct Labeled<'a> {
    label: &'static str,
    step: FileStep<'a>,
}

impl<'a> Labeled<'a> {
    /// Write `contents` to `dest`, shown as `label`.
    pub fn new(label: &'static str, dest: &str, contents: Vec<u8>, opts: FileOpts<'a>) -> Self {
        Self {
            label,
            step: FileStep {
                path: dest.to_owned(),
                state: FileState::Contents(contents),
                opts,
            },
        }
    }
}

impl Step for Labeled<'_> {
    type Output = FileOutcome;

    fn summary(&self) -> String {
        let opts = opts_text(&self.step.opts);
        if opts.is_empty() {
            format!("{} {}", self.label, self.step.path)
        } else {
            format!("{} {} ({})", self.label, self.step.path, opts.join(", "))
        }
    }

    fn no_log(&self) -> bool {
        self.step.no_log()
    }

    async fn preview(&self, client: &SshClient) -> Result<Option<StepPreview>> {
        self.step.preview(client).await
    }

    async fn apply(&self, client: &SshClient) -> Result<StepOutcome<FileOutcome>> {
        self.step.apply(client).await
    }
}

/// Write `contents`, such as a file of your project, to `dest` on the job's
/// host, with the owner and permissions of `opts`. Only what differs is changed.
///
/// Rust's `include_bytes!` builds a file into the program, text or not. Its
/// path is relative to the `.rs` file it is written in, and a missing file
/// fails to compile:
///
/// ```ignore
/// copy(ctx, include_bytes!("../files/logo.png"), "/srv/www/logo.png", FileOpts::default()).await?;
/// ```
///
/// # Errors
///
/// For the reasons [`file`](crate::file()) gives.
pub async fn copy(ctx: &mut JobContext<'_>, contents: &[u8], dest: &str, opts: FileOpts<'_>) -> Result<FileOutcome> {
    ctx.step(Labeled::new("copy", dest, contents.to_vec(), opts)).await
}

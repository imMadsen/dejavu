use anyhow::Result;
use dejavu::{JobContext, SshClient, Step, StepOutcome, StepPreview};

use crate::file::{FileOpts, FileOutcome, FileState, FileStep, opts_text};

/// A [`FileStep`] that step mode shows with its own summary, such as where
/// [`copy!`](crate::copy!) got the file from.
pub struct Labeled {
    summary: String,
    step: FileStep,
}

impl Labeled {
    /// `step`, shown as `name` with where its contents came from.
    pub fn new(name: &str, from: &str, step: FileStep) -> Self {
        let opts = opts_text(&step.opts);
        let summary = if opts.is_empty() {
            format!("{name} {from} -> {}", step.path)
        } else {
            format!("{name} {from} -> {} ({})", step.path, opts.join(", "))
        };
        Self { summary, step }
    }
}

impl Step for Labeled {
    type Output = FileOutcome;

    fn summary(&self) -> String {
        self.summary.clone()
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

/// Copy the file `src` of your crate to `dest` on the job's host, and
/// evaluate to a future of its [`FileOutcome`].
///
/// `src` is a string literal, relative to the directory of the `Cargo.toml` of
/// the crate that calls this, so a collection's files go with it. The file is
/// built into the program, and any file works, text or not. `dest` gets the
/// owner and permissions of `opts`. Only what differs is changed.
///
/// ```ignore
/// copy!(ctx, "files/nginx.conf", "/etc/nginx/nginx.conf", FileOpts::default()).await?;
/// ```
///
/// # Errors
///
/// For the reasons [`file`](crate::file) gives. A missing `src` fails to compile.
#[macro_export]
macro_rules! copy {
    ($ctx:expr, $src:literal, $dest:expr, $opts:expr $(,)?) => {
        $crate::__private::copy(
            $ctx,
            ::core::concat!(::core::env!("CARGO_PKG_NAME"), ":", $src),
            ::core::include_bytes!(::core::concat!(::core::env!("CARGO_MANIFEST_DIR"), "/", $src)),
            $dest,
            $opts,
        )
    };
}

/// Write `contents`, built in from the file `from`, to `dest`. What
/// [`copy!`](crate::copy!) runs.
///
/// # Errors
///
/// For the reasons [`file`](crate::file) gives.
pub async fn copy<THost, TTag>(
    ctx: &mut JobContext<'_, THost, TTag>,
    from: &str,
    contents: &[u8],
    dest: &str,
    opts: FileOpts,
) -> Result<FileOutcome> {
    let step = FileStep {
        path: dest.to_owned(),
        state: FileState::Contents(contents.to_vec()),
        opts,
    };
    ctx.step(Labeled::new("copy", from, step)).await
}

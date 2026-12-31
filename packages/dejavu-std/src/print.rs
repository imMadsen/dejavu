//! Messages a job prints for whoever runs it, such as debug info.

use std::rc::Rc;

use dejavu::{JobContext, mask};

/// Shows what a job prints, such as in the run's log.
pub trait PrintHook {
    /// Show `message`, printed by the job on `host`.
    fn print(&self, host: &str, message: &str);
}

/// Where a run's prints go.
///
/// For a run's prints to be shown, put one in its
/// [`Hooks::extensions`](dejavu::Hooks::extensions).
pub struct Printer {
    hook: Rc<dyn PrintHook>,
}

impl Printer {
    /// Prints that go to `hook`.
    #[must_use]
    pub fn new(hook: Rc<dyn PrintHook>) -> Self {
        Self { hook }
    }
}

/// Print `message` for whoever runs the job, such as
/// `debug(ctx, &format!("kernel {release}"))`. It is shown with this
/// host's name, and is not a step: nothing waits for approval.
///
/// A [`Secret`](dejavu::Secret) in it is masked. A run without a [`Printer`]
/// drops it.
pub fn debug<THost, TTag>(ctx: &JobContext<'_, THost, TTag>, message: &str) {
    if let Some(printer) = ctx.extension::<Printer>() {
        printer.hook.print(ctx.host_name(), &mask(message));
    }
}

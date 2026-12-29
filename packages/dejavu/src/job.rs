use std::fmt::{self, Display};
use std::future::Future;
use std::pin::Pin;

use anyhow::Result;

use crate::context::JobContext;
use crate::inventory::{AnyOverride, Inventory};
use crate::vars::Explanation;

/// A boxed future that borrows for `'a`.
pub type BoxFuture<'a, TOutput> = Pin<Box<dyn Future<Output = TOutput> + 'a>>;

/// A job, with its type erased so that jobs of all types fit in one list.
pub type JobFn<THost, TTag> =
    Box<dyn for<'a, 'b> Fn(&'a mut JobContext<'b, THost, TTag>) -> BoxFuture<'a, Result<()>>>;

/// Give `job` the type of [`JobFn`], which a closure cannot work out by itself.
pub fn erase<THost, TTag, TJobFn>(job: TJobFn) -> JobFn<THost, TTag>
where
    TJobFn: for<'a, 'b> Fn(&'a mut JobContext<'b, THost, TTag>) -> BoxFuture<'a, Result<()>> + 'static,
{
    Box::new(job)
}

/// How to explain a job's variables on a host.
pub type ExplainFn<THost, TTag> = fn(&Inventory<THost, TTag>, &THost) -> Vec<Explanation>;

/// How to override a field of one of a job's configs from text.
pub type OverrideNamedFn = fn(&str, &str, &str) -> Option<Result<AnyOverride>>;

/// A named function that performs work on hosts.
pub struct Job<THost, TTag> {
    pub(crate) name: String,
    pub(crate) configs: Vec<&'static str>,
    pub(crate) explain: ExplainFn<THost, TTag>,
    pub(crate) override_named: OverrideNamedFn,
    pub(crate) run: JobFn<THost, TTag>,
}

impl<THost, TTag> Job<THost, TTag> {
    /// The name the job was added with.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The full type names of the configs it reads, if it was added with them.
    #[must_use]
    pub fn configs(&self) -> &[&'static str] {
        &self.configs
    }

    /// How each of its configs gets its value on `host`.
    #[must_use]
    pub fn explain(&self, inventory: &Inventory<THost, TTag>, host: &THost) -> Vec<Explanation> {
        (self.explain)(inventory, host)
    }
}

/// The error of a step or sync point once the run on a host was stopped, by a
/// [`StepHook`](crate::StepHook) or by a failure on another host.
#[derive(Debug)]
pub struct Stopped;

impl Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("stopped")
    }
}

impl std::error::Error for Stopped {}

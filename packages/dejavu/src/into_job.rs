use std::rc::Rc;

use anyhow::Result;

use crate::context::JobContext;
use crate::job::{JobFn, erase};
use crate::vars::Vars;

/// A function that can be added to an [`Inventory`](crate::Inventory) as a
/// job: an async fn that takes a [`JobContext`], and optionally the
/// [`Vars`] it reads, resolved for the host it runs on.
///
/// `TMarker` only tells the two kinds apart; it is inferred.
#[diagnostic::on_unimplemented(
    message = "this function is not a job",
    label = "not a job",
    note = "a job is `async fn(ctx: &mut JobContext<'_>, config: YourConfig) -> anyhow::Result<()>`; the config is optional",
    note = "the config must have `#[derive(Debug, Default, Config)]`"
)]
pub trait IntoJob<TMarker> {
    /// The configs the job reads.
    type Vars: Vars;

    /// The job with its type erased.
    fn into_job_fn(self) -> JobFn;
}

impl<TJob> IntoJob<()> for TJob
where
    TJob: AsyncFn(&mut JobContext<'_>) -> Result<()> + 'static,
{
    type Vars = ();

    fn into_job_fn(self) -> JobFn {
        let job = Rc::new(self);
        erase(move |ctx| {
            let job = Rc::clone(&job);
            Box::pin(async move { (*job)(ctx).await })
        })
    }
}

impl<TJob, TVars> IntoJob<(TVars,)> for TJob
where
    TVars: Vars,
    TJob: AsyncFn(&mut JobContext<'_>, TVars) -> Result<()> + 'static,
{
    type Vars = TVars;

    fn into_job_fn(self) -> JobFn {
        let job = Rc::new(self);
        erase(move |ctx| {
            let job = Rc::clone(&job);
            Box::pin(async move {
                let vars = ctx.vars::<TVars>();
                (*job)(ctx, vars).await
            })
        })
    }
}

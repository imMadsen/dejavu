use std::fmt::Display;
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
pub trait IntoJob<THost, TTag, TMarker> {
    /// The configs the job reads.
    type Vars: Vars;

    /// The job with its type erased.
    fn into_job_fn(self) -> JobFn<THost, TTag>;
}

impl<THost, TTag, TJob> IntoJob<THost, TTag, ()> for TJob
where
    TJob: AsyncFn(&mut JobContext<'_, THost, TTag>) -> Result<()> + 'static,
{
    type Vars = ();

    fn into_job_fn(self) -> JobFn<THost, TTag> {
        let job = Rc::new(self);
        erase(move |ctx| {
            let job = Rc::clone(&job);
            Box::pin(async move { (*job)(ctx).await })
        })
    }
}

impl<THost, TTag, TJob, TVars> IntoJob<THost, TTag, (TVars,)> for TJob
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
    TVars: Vars,
    TJob: AsyncFn(&mut JobContext<'_, THost, TTag>, TVars) -> Result<()> + 'static,
{
    type Vars = TVars;

    fn into_job_fn(self) -> JobFn<THost, TTag> {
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

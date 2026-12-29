//! Waiting in a job, such as for a service to come back up.

use std::time::Duration;

use anyhow::Result;
use dejavu::JobContext;

/// Wait for `duration` before the job goes on, such as
/// `sleep(ctx, Duration::from_secs(5))`. It waits here, not on the host, and
/// is not a step: nothing waits for approval.
///
/// # Errors
///
/// If the run was stopped meanwhile.
pub async fn sleep<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, duration: Duration) -> Result<()> {
    let what = format!("sleeping for {duration:?}");
    ctx.unless_stopped(&what, async {
        tokio::time::sleep(duration).await;
        Ok(())
    })
    .await
}

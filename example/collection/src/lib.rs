//! A small dejavu collection: a team's accounts on every host.
//!
//! Its jobs are in [`jobs`]. Add them to your inventory under any name, and
//! override their configs:
//!
//! ```ignore
//! use dejavu_team::{TeamConfig, jobs};
//!
//! .override_config(Tag::Global, |c: &mut TeamConfig| c.members = vec!["ana".into(), "bo".into()])
//! .job("setup_team", jobs::setup_team)
//! ```
//!
//! Its [`steps`] work in your own jobs too:
//!
//! ```ignore
//! steps::user(ctx, "deploy", UserOpts::default()).await?;
//! ```

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

pub mod jobs;
pub mod steps;

pub use jobs::setup_team::TeamConfig;

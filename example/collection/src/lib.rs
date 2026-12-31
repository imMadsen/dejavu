//! A small dejavu collection: a team's accounts on every host.
//!
//! Add its job to your inventory under any name, and override its config:
//!
//! ```ignore
//! .override_config(Tag::Global, |c: &mut TeamConfig| c.members = vec!["ana".into(), "bo".into()])
//! .job("setup_team", setup_team)
//! ```
//!
//! Its commands work in your own jobs too:
//!
//! ```ignore
//! dejavu_team::user(ctx, "deploy", UserOpts::default()).await?;
//! ```

#![expect(
    clippy::future_not_send,
    reason = "a run drives every host on one task, so nothing needs to be Send"
)]

mod account;
mod setup_team;

pub use account::{GroupStep, UserOpts, UserStep, group, user};
pub use setup_team::{TeamConfig, setup_team};

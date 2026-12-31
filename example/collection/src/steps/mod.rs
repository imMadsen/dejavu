//! Steps to use in your own jobs, such as
//! `user(ctx, "deploy", UserOpts::default()).await?`.

mod account;

pub use account::{GroupStep, UserOpts, UserStep, group, user};

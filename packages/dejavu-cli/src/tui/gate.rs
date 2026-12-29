//! Approving steps from the view, one host at a time, and redrawing as a run
//! goes.

use std::cell::RefCell;

use anyhow::Result;
use dejavu::{BoxFuture, StepVerdict};
use tokio::sync::{Notify, oneshot};

use crate::record::StepRecord;
use crate::recorder::{RunObserver, StepGate};

/// Holds each host's step until the user answers it.
#[derive(Default)]
pub struct ApprovalGate {
    waiting: RefCell<Vec<(String, oneshot::Sender<StepVerdict>)>>,
}

impl ApprovalGate {
    /// Answer `host`'s waiting step. Whether it was waiting.
    pub fn answer(&self, host: &str, verdict: StepVerdict) -> bool {
        let mut waiting = self.waiting.borrow_mut();
        // A host stopped meanwhile no longer listens.
        waiting.retain(|(_, sender)| !sender.is_closed());
        let Some(index) = waiting.iter().position(|(name, _)| name == host) else {
            return false;
        };
        let (_, sender) = waiting.swap_remove(index);
        sender.send(verdict).is_ok()
    }

    pub fn waiting_hosts(&self) -> Vec<String> {
        self.waiting
            .borrow()
            .iter()
            .filter(|(_, sender)| !sender.is_closed())
            .map(|(name, _)| name.clone())
            .collect()
    }
}

impl StepGate for ApprovalGate {
    fn decide<'a>(&'a self, host: &'a str, _step: StepRecord) -> BoxFuture<'a, Result<StepVerdict>> {
        let (sender, answer) = oneshot::channel();
        self.waiting.borrow_mut().push((host.to_owned(), sender));
        // Dropped unanswered only if the view closed: nobody is left to approve.
        Box::pin(async move { Ok(answer.await.unwrap_or(StepVerdict::Stop)) })
    }
}

/// Wakes the view whenever the record of a run changes.
#[derive(Default)]
pub struct Redraw {
    pub notify: Notify,
}

impl RunObserver for Redraw {
    fn updated(&self) {
        self.notify.notify_one();
    }
}

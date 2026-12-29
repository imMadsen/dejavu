use std::cell::RefCell;

use tokio::sync::Notify;

use crate::job::Stopped;

/// Lets the hosts of one run wait for each other, and stops them all at once.
///
/// Unlike a barrier, a host that has finished no longer counts, so the others
/// never wait for it; and once the run is stopped, waiting hosts are released.
pub struct RunControl {
    state: RefCell<ControlState>,
    notify: Notify,
}

struct ControlState {
    /// Hosts whose job has not finished.
    running: usize,
    /// Hosts waiting at the current sync point.
    arrived: usize,
    /// Goes up each time the waiting hosts are released.
    generation: u64,
    stopped: bool,
}

impl RunControl {
    /// Control a run on `running` hosts.
    pub const fn new(running: usize) -> Self {
        Self {
            state: RefCell::new(ControlState {
                running,
                arrived: 0,
                generation: 0,
                stopped: false,
            }),
            notify: Notify::const_new(),
        }
    }

    /// Whether the run was stopped.
    pub fn is_stopped(&self) -> bool {
        self.state.borrow().stopped
    }

    /// Stop the run on every host at its next step or sync point.
    pub fn stop(&self) {
        self.state.borrow_mut().stopped = true;
        self.notify.notify_waiters();
    }

    /// A host's job has finished: stop waiting for it.
    pub fn finish(&self) {
        let mut state = self.state.borrow_mut();
        state.running = state.running.saturating_sub(1);
        if state.arrived > 0 && state.arrived >= state.running {
            self.release(&mut state);
        }
    }

    /// Wait until every running host has reached a sync point.
    pub async fn sync(&self) -> Result<(), Stopped> {
        let generation = {
            let mut state = self.state.borrow_mut();
            if state.stopped {
                return Err(Stopped);
            }
            state.arrived += 1;
            if state.arrived >= state.running {
                self.release(&mut state);
                return Ok(());
            }
            state.generation
        };
        loop {
            // Made before the check, so a release in between is not missed.
            let notified = self.notify.notified();
            {
                let state = self.state.borrow();
                if state.generation != generation {
                    return Ok(());
                }
                if state.stopped {
                    return Err(Stopped);
                }
            }
            notified.await;
        }
    }

    /// Wait until the run is stopped.
    pub async fn stopped(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_stopped() {
                return;
            }
            notified.await;
        }
    }

    fn release(&self, state: &mut ControlState) {
        state.arrived = 0;
        state.generation = state.generation.wrapping_add(1);
        self.notify.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use futures_util::future::join;

    use super::RunControl;

    #[tokio::test]
    async fn a_finished_host_does_not_block_sync() {
        let control = RunControl::new(2);
        let waiting = control.sync();
        let finishing = async { control.finish() };
        let (synced, ()) = join(waiting, finishing).await;
        assert!(synced.is_ok(), "released once the other host finished");
    }

    #[tokio::test]
    async fn stopping_releases_waiting_hosts() {
        let control = RunControl::new(2);
        let waiting = control.sync();
        let stopping = async { control.stop() };
        let (synced, ()) = join(waiting, stopping).await;
        assert!(synced.is_err(), "a stopped run fails the sync");
    }

    #[tokio::test]
    async fn all_hosts_meet_again_and_again() {
        let control = RunControl::new(2);
        for _ in 0..3 {
            let (first, second) = join(control.sync(), control.sync()).await;
            assert!(first.is_ok() && second.is_ok(), "both hosts pass");
        }
    }
}

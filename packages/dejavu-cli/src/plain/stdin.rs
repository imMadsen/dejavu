//! Lines typed on stdin, shared by everything that asks in plain mode.

use std::cell::OnceCell;
use std::io::{BufRead as _, IsTerminal as _};

use anyhow::Result;
use tokio::sync::{Mutex, MutexGuard, mpsc};

use super::hidden::HiddenTyping;

pub type StdinReceiver = mpsc::UnboundedReceiver<String>;

/// Reads stdin once something asks, and lets askers take turns.
pub struct StdinLines {
    lines: OnceCell<Mutex<StdinReceiver>>,
    /// Whether stdin is a person at a terminal, rather than a pipe or a file.
    interactive: bool,
}

impl StdinLines {
    pub fn new() -> Self {
        Self {
            lines: OnceCell::new(),
            interactive: std::io::stdin().is_terminal(),
        }
    }

    /// Wait for a turn to ask. Holding the guard is what makes askers take
    /// turns. At a terminal, lines typed before the turn, such as an extra
    /// Enter, are forgotten so they do not answer it; piped lines are all kept.
    pub async fn turn(&self) -> MutexGuard<'_, StdinReceiver> {
        let mut lines = self.lines.get_or_init(read_stdin).lock().await;
        if self.interactive {
            while lines.try_recv().is_ok() {}
        }
        lines
    }

    /// Stop showing what is typed, until the result is dropped. `None` if
    /// stdin is not a terminal, which shows nothing anyway.
    pub fn hide_typing(&self) -> Result<Option<HiddenTyping>> {
        if self.interactive { HiddenTyping::start().map(Some) } else { Ok(None) }
    }
}

fn read_stdin() -> Mutex<StdinReceiver> {
    // Read on a plain thread rather than a tokio blocking task: if the run
    // stops while it waits for a line, the process can still exit.
    let (sender, lines) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    Mutex::new(lines)
}

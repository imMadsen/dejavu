//! Asking on stdin whether to apply each step (`--step --plain`).

use std::io::Write as _;
use std::rc::Rc;

use anyhow::Result;
use dejavu::{BoxFuture, StepVerdict};

use crate::color::{BOLD_YELLOW, Painter};
use crate::record::StepRecord;
use crate::recorder::StepGate;

use super::stdin::StdinLines;
use super::step_text;

/// Shows each step with its diff and waits for Enter. Hosts take turns: one
/// host's prompt is answered before the next is shown.
pub struct StepPrompt {
    stdin: Rc<StdinLines>,
    painter: Painter,
}

impl StepPrompt {
    pub fn new(stdin: Rc<StdinLines>) -> Self {
        Self {
            stdin,
            painter: Painter::stderr(),
        }
    }
}

impl StepGate for StepPrompt {
    fn decide<'a>(&'a self, host: &'a str, step: StepRecord) -> BoxFuture<'a, Result<StepVerdict>> {
        Box::pin(async move {
            let mut lines = self.stdin.turn().await;
            {
                let mut stderr = std::io::stderr().lock();
                write!(
                    stderr,
                    "\n{}{} ",
                    step_text(self.painter, host, &step),
                    self.painter.paint(BOLD_YELLOW, "Enter to apply, q to stop:")
                )?;
                stderr.flush()?;
            }
            // Stopping on the end of stdin too: nobody is left to answer.
            match lines.recv().await {
                Some(line) if !line.trim().eq_ignore_ascii_case("q") => Ok(StepVerdict::Apply),
                Some(_) | None => Ok(StepVerdict::Stop),
            }
        })
    }
}

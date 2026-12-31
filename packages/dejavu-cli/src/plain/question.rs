//! Asking a run's questions on stdin.

use std::io::Write as _;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use dejavu::BoxFuture;
use dejavu_std::{Question, QuestionHook, QuestionKind};

use crate::color::{BOLD, BOLD_YELLOW, CYAN, Painter, RED};

use super::stdin::StdinLines;

/// Asks until the answer is one the question takes. Fails at the end of
/// stdin, saying how to set the field with `-e` instead.
pub struct QuestionPrompt {
    stdin: Rc<StdinLines>,
    painter: Painter,
}

impl QuestionPrompt {
    pub fn new(stdin: Rc<StdinLines>) -> Self {
        Self {
            stdin,
            painter: Painter::stderr(),
        }
    }

    fn question_text(&self, question: &Question) -> String {
        let paint = self.painter;
        let mut text = format!(
            "\n{} {}",
            paint.paint(BOLD_YELLOW, &format!("? {}", question.message)),
            paint.paint(CYAN, &format!("({})", question.config))
        );
        match &question.kind {
            QuestionKind::Text => text.push_str(": "),
            QuestionKind::Secret => text.push_str(" (not shown as you type): "),
            QuestionKind::Confirm => text.push_str(&paint.paint(BOLD, " [y/n]: ")),
            QuestionKind::Select(options) => {
                let numbered: Vec<String> = (1..)
                    .zip(options)
                    .map(|(number, option)| format!("\n  {}) {option}", paint.paint(BOLD, &number.to_string())))
                    .collect();
                text.push_str(&numbered.concat());
                text.push_str(&paint.paint(BOLD, &format!("\nnumber or name, 1-{}: ", options.len())));
            }
        }
        text
    }
}

/// A select's option by its number, or the line as it was typed.
fn by_number(question: &Question, line: &str) -> String {
    let QuestionKind::Select(options) = &question.kind else {
        return line.to_owned();
    };
    let number = line.trim().parse::<usize>().ok();
    number
        .and_then(|number| options.get(number.checked_sub(1)?))
        .map_or_else(|| line.to_owned(), Clone::clone)
}

impl QuestionHook for QuestionPrompt {
    fn ask<'a>(&'a self, question: &'a Question) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            let mut lines = self.stdin.turn().await;
            let hidden = match question.kind {
                QuestionKind::Secret => self.stdin.hide_typing()?,
                QuestionKind::Text | QuestionKind::Confirm | QuestionKind::Select(_) => None,
            };
            let answer = loop {
                {
                    let mut stderr = std::io::stderr().lock();
                    write!(stderr, "{}", self.question_text(question))?;
                    stderr.flush()?;
                }
                let Some(line) = lines.recv().await else {
                    break None;
                };
                let answer = by_number(question, &line);
                match question.check(&answer) {
                    Ok(_) => break Some(answer),
                    Err(err) => writeln!(std::io::stderr(), "{}", self.painter.paint(RED, &format!("{err:#}")))?,
                }
            };
            if let Some(hidden) = hidden {
                drop(hidden);
                // The Enter that ended the answer was not shown either.
                writeln!(std::io::stderr())?;
            }
            drop(lines);
            let config = &question.config;
            answer.with_context(|| format!("{:?} has no answer; set it with -e {config}.FIELD=...", question.message))
        })
    }
}

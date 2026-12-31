//! Asking a run's questions in a popup over the view.

use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Result, bail};
use dejavu::BoxFuture;
use dejavu_std::{Question, QuestionHook, QuestionKind};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize as _};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use tokio::sync::oneshot;

use super::gate::Redraw;

/// A question on screen, and what has been typed or chosen so far.
struct OpenQuestion {
    question: Question,
    typed: String,
    choice: usize,
    /// Sends `None` if the user leaves it unanswered.
    sender: oneshot::Sender<Option<String>>,
}

/// Holds the questions of a run until the user answers them, first come first.
pub struct QuestionGate {
    open: RefCell<Vec<OpenQuestion>>,
    redraw: Rc<Redraw>,
}

impl QuestionGate {
    pub const fn new(redraw: Rc<Redraw>) -> Self {
        Self {
            open: RefCell::new(Vec::new()),
            redraw,
        }
    }

    /// Whether a question waits for an answer.
    pub fn is_asking(&self) -> bool {
        let mut open = self.open.borrow_mut();
        // A run stopped meanwhile no longer listens.
        open.retain(|open| !open.sender.is_closed());
        !open.is_empty()
    }

    /// Handle a key meant for the question on screen.
    pub fn key(&self, key: KeyEvent) {
        let mut open = self.open.borrow_mut();
        let Some(current) = open.first_mut() else {
            return;
        };
        let answer = match (&current.question.kind, key.code) {
            (_, KeyCode::Esc) => Some(None),
            (QuestionKind::Text | QuestionKind::Secret, KeyCode::Enter) => Some(Some(current.typed.clone())),
            (QuestionKind::Text | QuestionKind::Secret, KeyCode::Backspace) => {
                current.typed.pop();
                None
            }
            (QuestionKind::Text | QuestionKind::Secret, KeyCode::Char(typed)) => {
                current.typed.push(typed);
                None
            }
            (QuestionKind::Confirm, KeyCode::Char('y')) => Some(Some("yes".to_owned())),
            (QuestionKind::Confirm, KeyCode::Char('n')) => Some(Some("no".to_owned())),
            (QuestionKind::Select(_), KeyCode::Up | KeyCode::Char('k')) => {
                current.choice = current.choice.saturating_sub(1);
                None
            }
            (QuestionKind::Select(options), KeyCode::Down | KeyCode::Char('j')) => {
                current.choice = (current.choice + 1).min(options.len().saturating_sub(1));
                None
            }
            (QuestionKind::Select(options), KeyCode::Enter) => options.get(current.choice).cloned().map(Some),
            _ => None,
        };
        if let Some(answer) = answer {
            let answered = open.remove(0);
            // Nobody listens if the run stopped meanwhile; nothing to do then.
            answered.sender.send(answer).unwrap_or_default();
        }
    }

    /// The keys of the question on screen.
    pub fn help(&self) -> &'static str {
        match self.open.borrow().first().map(|open| &open.question.kind) {
            Some(QuestionKind::Confirm) => "y yes · n no · esc leave unanswered, which stops the run",
            Some(QuestionKind::Select(_)) => "↑↓ choose · enter answer · esc leave unanswered, which stops the run",
            Some(QuestionKind::Secret) => "type the answer, which is not shown · enter answer · esc leave unanswered, which stops the run",
            Some(QuestionKind::Text) | None => "type the answer · enter answer · esc leave unanswered, which stops the run",
        }
    }

    /// Draw the question on screen, if there is one, over `area`.
    pub fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        let open = self.open.borrow();
        let Some(current) = open.first() else {
            return;
        };
        let mut lines = vec![Line::from(current.question.message.clone()).bold(), Line::from("")];
        match &current.question.kind {
            QuestionKind::Text | QuestionKind::Secret => {
                let shown = if matches!(current.question.kind, QuestionKind::Secret) {
                    "•".repeat(current.typed.chars().count())
                } else {
                    current.typed.clone()
                };
                lines.push(Line::from(vec![
                    Span::from(shown).bold(),
                    Span::from("█").cyan(),
                ]));
            }
            QuestionKind::Confirm => lines.push(Line::from(vec![
                Span::from("y").bold().yellow(),
                Span::from(" yes   "),
                Span::from("n").bold().yellow(),
                Span::from(" no"),
            ])),
            QuestionKind::Select(options) => {
                for (index, option) in options.iter().enumerate() {
                    let line = Line::from(format!(" {option} "));
                    lines.push(if index == current.choice { line.white().on_blue() } else { line });
                }
            }
        }
        let widest = lines.iter().map(Line::width).max().unwrap_or(0);
        let width = u16::try_from(widest + 4).unwrap_or(u16::MAX).clamp(40, area.width);
        let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).min(area.height);
        let popup = Rect {
            x: area.x + (area.width - width) / 2,
            y: area.y + (area.height - height) / 2,
            width,
            height,
        };
        let block = Block::bordered()
            .border_style(Style::new().yellow())
            .title(Line::from(format!(" {} ", current.question.config)).yellow().bold());
        frame.render_widget(Clear, popup);
        frame.render_widget(Paragraph::new(lines).block(block), popup);
    }
}

impl QuestionHook for QuestionGate {
    fn ask<'a>(&'a self, question: &'a Question) -> BoxFuture<'a, Result<String>> {
        let (sender, answer) = oneshot::channel();
        self.open.borrow_mut().push(OpenQuestion {
            question: question.clone(),
            typed: String::new(),
            choice: 0,
            sender,
        });
        self.redraw.notify.notify_one();
        Box::pin(async move {
            // Dropped unanswered only if the view closed.
            match answer.await {
                Ok(Some(answer)) => Ok(answer),
                Ok(None) | Err(_) => bail!("{:?} was left unanswered", question.message),
            }
        })
    }
}

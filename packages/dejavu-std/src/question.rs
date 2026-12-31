//! Questions for whoever runs a job, for config fields no override set,
//! answered once per run.

use std::any::{TypeId, type_name};
use std::collections::HashMap;
use std::fmt::Display;
use std::ptr;
use std::rc::Rc;

use anyhow::{Context as _, Result, bail};
use dejavu::{BoxFuture, Config, JobContext, Secret, short_type_name};
use tokio::sync::Mutex;

/// What a question takes for an answer.
#[derive(Clone)]
pub enum QuestionKind {
    /// Any text.
    Text,
    /// Any text, which must not be shown while it is typed.
    Secret,
    /// Yes or no.
    Confirm,
    /// One of these options.
    Select(Vec<String>),
}

/// A question a job asks, such as `What is your name?`, for a config field
/// that no override set.
#[derive(Clone)]
pub struct Question {
    /// The config the field is of, such as `MotdConfig`.
    pub config: String,
    /// What to ask.
    pub message: String,
    /// What it takes for an answer.
    pub kind: QuestionKind,
}

impl Question {
    fn new<TConfig>(message: &str, kind: QuestionKind) -> Self {
        Self {
            config: short_type_name(type_name::<TConfig>()).to_owned(),
            message: message.to_owned(),
            kind,
        }
    }

    /// `answer` as this question keeps it: `yes` or `no` for
    /// [`QuestionKind::Confirm`], and the option as it was written for
    /// [`QuestionKind::Select`], which is matched ignoring case.
    ///
    /// # Errors
    ///
    /// If `answer` is not one this question takes.
    pub fn check(&self, answer: &str) -> Result<String> {
        match &self.kind {
            QuestionKind::Text | QuestionKind::Secret => Ok(answer.to_owned()),
            QuestionKind::Confirm => match answer.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" | "true" | "1" => Ok("yes".to_owned()),
                "n" | "no" | "false" | "0" => Ok("no".to_owned()),
                _ => bail!("takes yes or no, not {answer:?}"),
            },
            QuestionKind::Select(options) => match options
                .iter()
                .find(|option| option.eq_ignore_ascii_case(answer.trim()))
            {
                Some(option) => Ok(option.clone()),
                None => bail!("takes one of {}, not {answer:?}", options.join(", ")),
            },
        }
    }
}

/// Answers questions, such as by asking the user.
pub trait QuestionHook {
    /// An answer to `question`, which [`Question::check`] then checks.
    fn ask<'a>(&'a self, question: &'a Question) -> BoxFuture<'a, Result<String>>;
}

/// Which field of which config a question is for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FieldKey {
    config: TypeId,
    /// Where the field is within the config, which tells fields apart.
    offset: usize,
}

/// The answers of one run.
///
/// Each field is asked of the hook once, by the first host to need it, and
/// every host that needs it gets the same answer. Questions are asked one at
/// a time.
///
/// For a run's questions to be answered, put a new one in its
/// [`Hooks::extensions`](dejavu::Hooks::extensions).
pub struct Answers {
    known: Mutex<HashMap<FieldKey, String>>,
    hook: Option<Rc<dyn QuestionHook>>,
}

impl Answers {
    /// Answers asked of `hook`. Without a hook, every question fails.
    #[must_use]
    pub fn new(hook: Option<Rc<dyn QuestionHook>>) -> Self {
        Self {
            known: Mutex::new(HashMap::new()),
            hook,
        }
    }

    async fn answer(&self, key: FieldKey, question: &Question) -> Result<String> {
        // Held while asking, so that questions are asked one at a time.
        let mut known = self.known.lock().await;
        if let Some(answer) = known.get(&key) {
            return Ok(answer.clone());
        }
        let Some(hook) = &self.hook else {
            bail!("no {} override answers {:?}, and nobody to ask", question.config, question.message);
        };
        let answer = question.check(&hook.ask(question).await?)?;
        known.insert(key, answer.clone());
        drop(known);
        Ok(answer)
    }
}

/// A config field's value on this host, or where to keep its answer if no
/// override set it.
enum Found<TValue> {
    Set(TValue),
    Unset(FieldKey),
}

fn find<THost, TTag, TConfig, TValue, TField>(ctx: &JobContext<'_, THost, TTag>, field: &TField) -> Result<Found<TValue>>
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
    TConfig: Config,
    TValue: Clone,
    TField: Fn(&TConfig) -> &Option<TValue>,
{
    let config: TConfig = ctx.vars();
    let value = field(&config);
    if let Some(value) = value {
        return Ok(Found::Set(value.clone()));
    }
    let offset = ptr::from_ref(value)
        .addr()
        .checked_sub(ptr::from_ref(&config).addr())
        .filter(|offset| *offset < size_of::<TConfig>())
        .context("the question must be for a field of the config, such as |c: &MotdConfig| &c.owner")?;
    Ok(Found::Unset(FieldKey {
        config: TypeId::of::<TConfig>(),
        offset,
    }))
}

async fn ask<THost, TTag>(ctx: &mut JobContext<'_, THost, TTag>, key: FieldKey, question: &Question) -> Result<String> {
    let what = format!("asking {:?}", question.message);
    let answers = ctx
        .extension::<Answers>()
        .with_context(|| format!("{what}: this run takes no answers"))?;
    ctx.unless_stopped(&what, answers.answer(key, question)).await
}

/// What [`prompt`] can ask for: a `String`, or a [`Secret`], which is not
/// shown while it is typed.
pub trait Answer: Clone {
    /// How to ask for it.
    const KIND: QuestionKind;

    /// The answer `text` stands for.
    fn from_text(text: String) -> Self;
}

impl Answer for String {
    const KIND: QuestionKind = QuestionKind::Text;

    fn from_text(text: String) -> Self {
        text
    }
}

impl Answer for Secret {
    const KIND: QuestionKind = QuestionKind::Secret;

    fn from_text(text: String) -> Self {
        Self::new(&text)
    }
}

/// The text of a config field, asked for if no override set it on this host.
///
/// Such as `prompt(ctx, "Who looks after these hosts?", |c: &MotdConfig| &c.owner)`.
/// If the field is a [`Secret`], what is typed is not shown.
///
/// # Errors
///
/// If `field` does not return a field of the config, the run takes no
/// [`Answers`] or has nobody to ask, the [`QuestionHook`] fails, or the run
/// was stopped meanwhile.
pub async fn prompt<THost, TTag, TConfig, TAnswer, TField>(
    ctx: &mut JobContext<'_, THost, TTag>,
    message: &str,
    field: TField,
) -> Result<TAnswer>
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
    TConfig: Config,
    TAnswer: Answer,
    TField: Fn(&TConfig) -> &Option<TAnswer>,
{
    let question = Question::new::<TConfig>(message, TAnswer::KIND);
    match find(ctx, &field)? {
        Found::Set(value) => Ok(value),
        Found::Unset(key) => Ok(TAnswer::from_text(ask(ctx, key, &question).await?)),
    }
}

/// A yes or no config field, such as
/// `confirm(ctx, "Reload sshd?", |c: &SshdConfig| &c.reload)`; asked for if
/// no override set it on this host.
///
/// # Errors
///
/// As [`prompt`] does.
pub async fn confirm<THost, TTag, TConfig, TField>(
    ctx: &mut JobContext<'_, THost, TTag>,
    message: &str,
    field: TField,
) -> Result<bool>
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
    TConfig: Config,
    TField: Fn(&TConfig) -> &Option<bool>,
{
    let question = Question::new::<TConfig>(message, QuestionKind::Confirm);
    match find(ctx, &field)? {
        Found::Set(value) => Ok(value),
        Found::Unset(key) => Ok(ask(ctx, key, &question).await? == "yes"),
    }
}

/// A config field that is one of `options`, asked for if no override set it
/// on this host. The option as it is written in `options`.
///
/// ```ignore
/// select(ctx, "Which state?", &["live", "maintenance"], |c: &MotdConfig| &c.status)
/// ```
///
/// # Errors
///
/// As [`prompt`] does, and if an override set it to something not in `options`.
pub async fn select<THost, TTag, TConfig, TField>(
    ctx: &mut JobContext<'_, THost, TTag>,
    message: &str,
    options: &[&str],
    field: TField,
) -> Result<String>
where
    THost: PartialEq + Display,
    TTag: Ord + Display,
    TConfig: Config,
    TField: Fn(&TConfig) -> &Option<String>,
{
    let options = options.iter().map(|&option| option.to_owned()).collect();
    let question = Question::new::<TConfig>(message, QuestionKind::Select(options));
    match find(ctx, &field)? {
        Found::Set(value) => question
            .check(&value)
            .with_context(|| format!("{}'s answer to {message:?}", question.config)),
        Found::Unset(key) => ask(ctx, key, &question).await,
    }
}

#[cfg(test)]
mod tests {
    use super::{Question, QuestionKind};

    fn question(kind: QuestionKind) -> Question {
        Question {
            config: "TestConfig".to_owned(),
            message: "?".to_owned(),
            kind,
        }
    }

    #[test]
    fn confirm_takes_yes_or_no() {
        let confirm = question(QuestionKind::Confirm);
        assert_eq!(confirm.check(" Y ").unwrap(), "yes", "y is yes");
        assert_eq!(confirm.check("false").unwrap(), "no", "false is no");
        assert!(confirm.check("maybe").is_err(), "maybe is neither");
    }

    #[test]
    fn select_takes_an_option_ignoring_case() {
        let select = question(QuestionKind::Select(vec!["Staging".to_owned(), "prod".to_owned()]));
        assert_eq!(select.check("staging").unwrap(), "Staging", "kept as written");
        assert!(select.check("dev").is_err(), "not an option");
    }
}

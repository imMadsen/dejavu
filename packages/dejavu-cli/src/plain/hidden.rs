//! Hiding what is typed at the terminal, such as a password.

#[cfg(not(unix))]
pub use other::HiddenTyping;
#[cfg(unix)]
pub use unix::HiddenTyping;

#[cfg(unix)]
mod unix {
    use std::io::stdin;
    use std::sync::Once;

    use anyhow::{Context as _, Result};
    use rustix::termios::{LocalModes, OptionalActions, Termios, tcgetattr, tcsetattr};
    use tokio::signal::unix::{Signal, SignalKind, signal};

    /// The exit status of a program that Ctrl-C ended.
    const INTERRUPTED: i32 = 130;

    static WATCH_INTERRUPT: Once = Once::new();

    /// The terminal does not show what is typed until this is dropped.
    pub struct HiddenTyping {
        before: Termios,
    }

    impl HiddenTyping {
        pub fn start() -> Result<Self> {
            let before = tcgetattr(stdin()).context("reading the terminal's settings")?;
            // First, so that Ctrl-C never leaves the terminal hiding what is typed.
            let interrupt = signal(SignalKind::interrupt()).context("watching for Ctrl-C")?;
            WATCH_INTERRUPT.call_once(|| {
                drop(tokio::spawn(exit_on_interrupt(interrupt, before.clone())));
            });
            let mut hidden = before.clone();
            hidden.local_modes.remove(LocalModes::ECHO);
            tcsetattr(stdin(), OptionalActions::Now, &hidden).context("hiding what is typed")?;
            Ok(Self { before })
        }
    }

    impl Drop for HiddenTyping {
        fn drop(&mut self) {
            restore(&self.before);
        }
    }

    fn restore(before: &Termios) {
        // Nothing can be done if the terminal is gone.
        tcsetattr(stdin(), OptionalActions::Now, before).unwrap_or_default();
    }

    /// Watching for Ctrl-C turns off that it ends the program, for good: so
    /// this does it instead, also after the question was answered.
    #[expect(clippy::exit, reason = "Ctrl-C ends the program, as it does without this")]
    async fn exit_on_interrupt(mut interrupt: Signal, before: Termios) {
        interrupt.recv().await;
        restore(&before);
        std::process::exit(INTERRUPTED);
    }
}

#[cfg(not(unix))]
mod other {
    use anyhow::{Result, bail};

    pub struct HiddenTyping;

    impl HiddenTyping {
        pub fn start() -> Result<Self> {
            bail!("cannot hide what is typed on this system; use the interactive view, or set the field with -e")
        }
    }
}

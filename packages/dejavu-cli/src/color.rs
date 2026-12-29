//! Coloring the output, when it goes to a terminal.

use std::io::IsTerminal;

pub const BOLD: &str = "\x1b[1m";
pub const DIM: &str = "\x1b[2m";
pub const RED: &str = "\x1b[31m";
pub const GREEN: &str = "\x1b[32m";
pub const YELLOW: &str = "\x1b[33m";
pub const CYAN: &str = "\x1b[36m";
pub const BOLD_RED: &str = "\x1b[1;31m";
pub const BOLD_GREEN: &str = "\x1b[1;32m";
pub const BOLD_YELLOW: &str = "\x1b[1;33m";
const RESET: &str = "\x1b[0m";

/// The colors host names are shown in, so the output of hosts running at once
/// is easy to tell apart. None of them means ok, changed or failed.
const HOST_COLORS: [&str; 4] = ["\x1b[1;36m", "\x1b[1;35m", "\x1b[1;34m", "\x1b[1;96m"];

/// Colors text, or leaves it plain when the output is not a terminal or
/// `NO_COLOR` is set.
#[derive(Clone, Copy)]
pub struct Painter {
    enabled: bool,
}

impl Painter {
    /// Color if `stream` is a terminal and `NO_COLOR` is not set.
    pub fn for_stream<TStream: IsTerminal>(stream: &TStream) -> Self {
        let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        Self {
            enabled: stream.is_terminal() && !no_color,
        }
    }

    /// Never color, such as for text a widget colors itself.
    pub const fn plain() -> Self {
        Self { enabled: false }
    }

    /// For text written to stderr, where everything but listings goes.
    pub fn stderr() -> Self {
        Self::for_stream(&std::io::stderr())
    }

    /// `text` in `color`, which is one of this module's constants.
    pub fn paint(self, color: &str, text: &str) -> String {
        if self.enabled && !color.is_empty() {
            format!("{color}{text}{RESET}")
        } else {
            text.to_owned()
        }
    }

    /// `[host]`, in the host's own color.
    pub fn host_tag(self, host: &str) -> String {
        self.paint(host_color(host), &format!("[{host}]"))
    }

    /// The host's name in its own color.
    pub fn host(self, host: &str) -> String {
        self.paint(host_color(host), host)
    }
}

/// The same color for the same host every time, from a hash of its name.
fn host_color(host: &str) -> &'static str {
    let hash = host.bytes().fold(0_usize, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    HOST_COLORS
        .get(hash % HOST_COLORS.len())
        .copied()
        .unwrap_or(BOLD)
}

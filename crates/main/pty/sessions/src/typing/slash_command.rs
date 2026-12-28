//! Whether a message is a command of the agent's CLI.

use std::sync::LazyLock;

use kangentic_shared_domain::js;
use regex::Regex;

#[expect(
    clippy::expect_used,
    reason = "the pattern is fixed, and a test compiles it"
)]
static SLASH_COMMAND_HEAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"^/[A-Za-z][0-9A-Za-z_:.-]*(?:{}|\z)", js::SPACE))
        .expect("a valid pattern")
});

/// `/name` at the start, and then nothing or a space. A path such as `/usr/bin` is none.
#[must_use]
pub fn is_slash_command(message: &str) -> bool {
    SLASH_COMMAND_HEAD.is_match(js::trim_start(message))
}

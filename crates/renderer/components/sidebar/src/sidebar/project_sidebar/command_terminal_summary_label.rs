use kangentic_i18n::t;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

/// How many Command Terminals of a project run, and what they do.
#[must_use]
pub fn command_terminal_summary_label(count: usize, tone: CommandTerminalTone) -> String {
    match tone {
        CommandTerminalTone::Thinking => t!(
            "{count, plural, one {# Command Terminal running (working)} other {# Command Terminals running (working)}}",
            count = count
        ),
        CommandTerminalTone::Idle => t!(
            "{count, plural, one {# Command Terminal running (needs you)} other {# Command Terminals running (needs you)}}",
            count = count
        ),
        CommandTerminalTone::Rest => t!(
            "{count, plural, one {# Command Terminal running (resting)} other {# Command Terminals running (resting)}}",
            count = count
        ),
    }
}

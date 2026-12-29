//! What each character does in each state of the parser.
//!
//! The rows of `VT500_TRANSITION_TABLE` in `common/parser/EscapeSequenceParser.ts` of xterm.js, in its order: a later
//! row takes the place of an earlier one.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

/// What the parser is in the middle of. The order counts: xterm has a fast way up to a state, and so has the parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(super) enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    SosPmString,
    OscString,
    DcsEntry,
    DcsParam,
    DcsIgnore,
    DcsIntermediate,
    DcsPassthrough,
    ApcEntry,
    ApcIntermediate,
    ApcPassthrough,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Action {
    Ignore,
    Error,
    Print,
    Execute,
    OscStart,
    OscPut,
    OscEnd,
    CsiDispatch,
    Param,
    Collect,
    EscDispatch,
    Clear,
    DcsHook,
    DcsPut,
    DcsUnhook,
    ApcStart,
    ApcPut,
    ApcEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub(super) action: Action,
    pub(super) next: State,
}

/// Stands for every character from U+00A0 on.
pub(super) const NON_ASCII_PRINTABLE: u8 = 0xA0;
const CODES: usize = NON_ASCII_PRINTABLE as usize + 1;
const STATES: usize = State::ApcPassthrough as usize + 1;

type Table = [[Step; CODES]; STATES];

pub(super) static TABLE: Table = build();

const ALL: [State; STATES] = [
    State::Ground,
    State::Escape,
    State::EscapeIntermediate,
    State::CsiEntry,
    State::CsiParam,
    State::CsiIntermediate,
    State::CsiIgnore,
    State::SosPmString,
    State::OscString,
    State::DcsEntry,
    State::DcsParam,
    State::DcsIgnore,
    State::DcsIntermediate,
    State::DcsPassthrough,
    State::ApcEntry,
    State::ApcIntermediate,
    State::ApcPassthrough,
];

const fn add(table: &mut Table, code: u8, state: State, action: Action, next: State) {
    table[state as usize][code as usize] = Step { action, next };
}

/// Adds the codes from `first` up to and with `last`.
const fn range(table: &mut Table, first: u8, last: u8, state: State, action: Action, next: State) {
    let mut code = first;
    while code <= last {
        add(table, code, state, action, next);
        code += 1;
    }
}

const fn printables(table: &mut Table, state: State, action: Action, next: State) {
    range(table, 0x20, 0x7E, state, action, next);
}

const fn executables(table: &mut Table, state: State, action: Action, next: State) {
    range(table, 0x00, 0x17, state, action, next);
    add(table, 0x19, state, action, next);
    range(table, 0x1C, 0x1F, state, action, next);
}

#[expect(
    clippy::too_many_lines,
    reason = "one row of xterm's table is one line"
)]
const fn build() -> Table {
    use Action as Do;
    use State as At;

    let mut built = [[Step {
        action: Do::Error,
        next: At::Ground,
    }; CODES]; STATES];
    let table = &mut built;

    printables(table, At::Ground, Do::Print, At::Ground);
    // In every state.
    let mut index = 0;
    while index < STATES {
        let state = ALL[index];
        add(table, 0x18, state, Do::Execute, At::Ground);
        add(table, 0x1A, state, Do::Execute, At::Ground);
        range(table, 0x80, 0x97, state, Do::Execute, At::Ground);
        range(table, 0x99, 0x9A, state, Do::Execute, At::Ground);
        add(table, 0x9C, state, Do::Ignore, At::Ground);
        add(table, 0x1B, state, Do::Clear, At::Escape);
        add(table, 0x9D, state, Do::OscStart, At::OscString);
        add(table, 0x98, state, Do::Ignore, At::SosPmString);
        add(table, 0x9E, state, Do::Ignore, At::SosPmString);
        add(table, 0x9F, state, Do::Clear, At::ApcEntry);
        add(table, 0x9B, state, Do::Clear, At::CsiEntry);
        add(table, 0x90, state, Do::Clear, At::DcsEntry);
        index += 1;
    }
    // Control characters and DEL.
    executables(table, At::Ground, Do::Execute, At::Ground);
    executables(table, At::Escape, Do::Execute, At::Escape);
    add(table, 0x7F, At::Escape, Do::Ignore, At::Escape);
    executables(table, At::OscString, Do::Ignore, At::OscString);
    executables(table, At::CsiEntry, Do::Execute, At::CsiEntry);
    add(table, 0x7F, At::CsiEntry, Do::Ignore, At::CsiEntry);
    executables(table, At::CsiParam, Do::Execute, At::CsiParam);
    add(table, 0x7F, At::CsiParam, Do::Ignore, At::CsiParam);
    executables(table, At::CsiIgnore, Do::Execute, At::CsiIgnore);
    executables(table, At::CsiIntermediate, Do::Execute, At::CsiIntermediate);
    add(
        table,
        0x7F,
        At::CsiIntermediate,
        Do::Ignore,
        At::CsiIntermediate,
    );
    executables(
        table,
        At::EscapeIntermediate,
        Do::Execute,
        At::EscapeIntermediate,
    );
    add(
        table,
        0x7F,
        At::EscapeIntermediate,
        Do::Ignore,
        At::EscapeIntermediate,
    );
    // OSC.
    add(table, b']', At::Escape, Do::OscStart, At::OscString);
    printables(table, At::OscString, Do::OscPut, At::OscString);
    add(table, 0x7F, At::OscString, Do::OscPut, At::OscString);
    add(table, 0x9C, At::OscString, Do::OscEnd, At::Ground);
    add(table, 0x1B, At::OscString, Do::OscEnd, At::Ground);
    add(table, 0x18, At::OscString, Do::OscEnd, At::Ground);
    add(table, 0x1A, At::OscString, Do::OscEnd, At::Ground);
    add(table, 0x07, At::OscString, Do::OscEnd, At::Ground);
    range(table, 0x1C, 0x1F, At::OscString, Do::Ignore, At::OscString);
    // SOS and PM.
    add(table, b'X', At::Escape, Do::Ignore, At::SosPmString);
    add(table, b'^', At::Escape, Do::Ignore, At::SosPmString);
    printables(table, At::SosPmString, Do::Ignore, At::SosPmString);
    executables(table, At::SosPmString, Do::Ignore, At::SosPmString);
    add(table, 0x9C, At::SosPmString, Do::Ignore, At::Ground);
    add(table, 0x7F, At::SosPmString, Do::Ignore, At::SosPmString);
    // APC.
    add(table, b'_', At::Escape, Do::Clear, At::ApcEntry);
    executables(table, At::ApcEntry, Do::Ignore, At::ApcEntry);
    add(table, 0x7F, At::ApcEntry, Do::Ignore, At::ApcEntry);
    range(
        table,
        0x20,
        0x2F,
        At::ApcEntry,
        Do::Collect,
        At::ApcIntermediate,
    );
    range(
        table,
        0x30,
        0x7E,
        At::ApcEntry,
        Do::ApcStart,
        At::ApcPassthrough,
    );
    range(
        table,
        0x30,
        0x7E,
        At::ApcIntermediate,
        Do::ApcStart,
        At::ApcPassthrough,
    );
    executables(table, At::ApcIntermediate, Do::Ignore, At::ApcIntermediate);
    range(
        table,
        0x20,
        0x2F,
        At::ApcIntermediate,
        Do::Collect,
        At::ApcIntermediate,
    );
    add(
        table,
        0x7F,
        At::ApcIntermediate,
        Do::Ignore,
        At::ApcIntermediate,
    );
    printables(table, At::ApcPassthrough, Do::ApcPut, At::ApcPassthrough);
    executables(table, At::ApcPassthrough, Do::Ignore, At::ApcPassthrough);
    range(
        table,
        0x08,
        0x0D,
        At::ApcPassthrough,
        Do::ApcPut,
        At::ApcPassthrough,
    );
    add(
        table,
        0x7F,
        At::ApcPassthrough,
        Do::Ignore,
        At::ApcPassthrough,
    );
    add(table, 0x1B, At::ApcPassthrough, Do::ApcEnd, At::Ground);
    add(table, 0x9C, At::ApcPassthrough, Do::ApcEnd, At::Ground);
    add(table, 0x18, At::ApcPassthrough, Do::ApcEnd, At::Ground);
    add(table, 0x1A, At::ApcPassthrough, Do::ApcEnd, At::Ground);
    // CSI.
    add(table, b'[', At::Escape, Do::Clear, At::CsiEntry);
    range(table, 0x40, 0x7E, At::CsiEntry, Do::CsiDispatch, At::Ground);
    range(table, 0x30, 0x3B, At::CsiEntry, Do::Param, At::CsiParam);
    range(table, 0x3C, 0x3F, At::CsiEntry, Do::Collect, At::CsiParam);
    range(table, 0x30, 0x3B, At::CsiParam, Do::Param, At::CsiParam);
    range(table, 0x40, 0x7E, At::CsiParam, Do::CsiDispatch, At::Ground);
    range(table, 0x3C, 0x3F, At::CsiParam, Do::Ignore, At::CsiIgnore);
    range(table, 0x20, 0x3F, At::CsiIgnore, Do::Ignore, At::CsiIgnore);
    add(table, 0x7F, At::CsiIgnore, Do::Ignore, At::CsiIgnore);
    range(table, 0x40, 0x7E, At::CsiIgnore, Do::Ignore, At::Ground);
    range(
        table,
        0x20,
        0x2F,
        At::CsiEntry,
        Do::Collect,
        At::CsiIntermediate,
    );
    range(
        table,
        0x20,
        0x2F,
        At::CsiIntermediate,
        Do::Collect,
        At::CsiIntermediate,
    );
    range(
        table,
        0x30,
        0x3F,
        At::CsiIntermediate,
        Do::Ignore,
        At::CsiIgnore,
    );
    range(
        table,
        0x40,
        0x7E,
        At::CsiIntermediate,
        Do::CsiDispatch,
        At::Ground,
    );
    range(
        table,
        0x20,
        0x2F,
        At::CsiParam,
        Do::Collect,
        At::CsiIntermediate,
    );
    // The other escape codes.
    range(
        table,
        0x20,
        0x2F,
        At::Escape,
        Do::Collect,
        At::EscapeIntermediate,
    );
    range(
        table,
        0x20,
        0x2F,
        At::EscapeIntermediate,
        Do::Collect,
        At::EscapeIntermediate,
    );
    range(
        table,
        0x30,
        0x7E,
        At::EscapeIntermediate,
        Do::EscDispatch,
        At::Ground,
    );
    range(table, 0x30, 0x4F, At::Escape, Do::EscDispatch, At::Ground);
    range(table, 0x51, 0x57, At::Escape, Do::EscDispatch, At::Ground);
    range(table, 0x59, 0x5A, At::Escape, Do::EscDispatch, At::Ground);
    add(table, b'\\', At::Escape, Do::EscDispatch, At::Ground);
    range(table, 0x60, 0x7E, At::Escape, Do::EscDispatch, At::Ground);
    // DCS.
    add(table, b'P', At::Escape, Do::Clear, At::DcsEntry);
    executables(table, At::DcsEntry, Do::Ignore, At::DcsEntry);
    add(table, 0x7F, At::DcsEntry, Do::Ignore, At::DcsEntry);
    range(
        table,
        0x20,
        0x2F,
        At::DcsEntry,
        Do::Collect,
        At::DcsIntermediate,
    );
    range(table, 0x30, 0x3B, At::DcsEntry, Do::Param, At::DcsParam);
    range(table, 0x3C, 0x3F, At::DcsEntry, Do::Collect, At::DcsParam);
    executables(table, At::DcsIgnore, Do::Ignore, At::DcsIgnore);
    range(table, 0x20, 0x7F, At::DcsIgnore, Do::Ignore, At::DcsIgnore);
    executables(table, At::DcsParam, Do::Ignore, At::DcsParam);
    add(table, 0x7F, At::DcsParam, Do::Ignore, At::DcsParam);
    range(table, 0x30, 0x3B, At::DcsParam, Do::Param, At::DcsParam);
    range(table, 0x3C, 0x3F, At::DcsParam, Do::Ignore, At::DcsIgnore);
    range(
        table,
        0x20,
        0x2F,
        At::DcsParam,
        Do::Collect,
        At::DcsIntermediate,
    );
    executables(table, At::DcsIntermediate, Do::Ignore, At::DcsIntermediate);
    add(
        table,
        0x7F,
        At::DcsIntermediate,
        Do::Ignore,
        At::DcsIntermediate,
    );
    range(
        table,
        0x20,
        0x2F,
        At::DcsIntermediate,
        Do::Collect,
        At::DcsIntermediate,
    );
    range(
        table,
        0x30,
        0x3F,
        At::DcsIntermediate,
        Do::Ignore,
        At::DcsIgnore,
    );
    range(
        table,
        0x40,
        0x7E,
        At::DcsIntermediate,
        Do::DcsHook,
        At::DcsPassthrough,
    );
    range(
        table,
        0x40,
        0x7E,
        At::DcsParam,
        Do::DcsHook,
        At::DcsPassthrough,
    );
    range(
        table,
        0x40,
        0x7E,
        At::DcsEntry,
        Do::DcsHook,
        At::DcsPassthrough,
    );
    executables(table, At::DcsPassthrough, Do::DcsPut, At::DcsPassthrough);
    printables(table, At::DcsPassthrough, Do::DcsPut, At::DcsPassthrough);
    add(
        table,
        0x7F,
        At::DcsPassthrough,
        Do::Ignore,
        At::DcsPassthrough,
    );
    add(table, 0x1B, At::DcsPassthrough, Do::DcsUnhook, At::Ground);
    add(table, 0x9C, At::DcsPassthrough, Do::DcsUnhook, At::Ground);
    add(table, 0x18, At::DcsPassthrough, Do::DcsUnhook, At::Ground);
    add(table, 0x1A, At::DcsPassthrough, Do::DcsUnhook, At::Ground);
    // Letters outside ASCII. Everywhere else they end the code, and are lost with it.
    let wide = NON_ASCII_PRINTABLE;
    add(table, wide, At::Ground, Do::Print, At::Ground);
    add(table, wide, At::OscString, Do::OscPut, At::OscString);
    add(table, wide, At::CsiIgnore, Do::Ignore, At::CsiIgnore);
    add(table, wide, At::DcsIgnore, Do::Ignore, At::DcsIgnore);
    add(
        table,
        wide,
        At::DcsPassthrough,
        Do::DcsPut,
        At::DcsPassthrough,
    );
    add(
        table,
        wide,
        At::ApcPassthrough,
        Do::ApcPut,
        At::ApcPassthrough,
    );
    built
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recording is xterm's own table: the action in the upper byte, the next state in the lower one.
    #[test]
    fn is_the_table_of_the_original() {
        // The compiler works out the constant one, and no count of lines sees that. So it is made here once more.
        let made: fn() -> Table = std::hint::black_box(build);
        let made = made();
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "parser-table") {
            let state: usize = case.argument(0);
            for table in [&TABLE, &made] {
                let steps: Vec<u16> = table[state]
                    .iter()
                    .map(|step| u16::from(step.action as u8) << 8 | u16::from(step.next as u8))
                    .collect();
                case.assert_returns(&steps);
            }
        }
    }
}

//! Splits output into plain text and escape codes, and hands them to the content.
//!
//! Follows `common/parser/EscapeSequenceParser.ts` of xterm.js: the same table of states, and the same fast ways
//! beside it, because in two rare cases a fast way gives another result than the table. Left out are handlers
//! that wait, and APC handlers, which the app has none of.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

mod parameters;
mod scan;
mod strings;
mod table;
#[cfg(test)]
mod tests;

pub(super) use parameters::Parameters;

use strings::{SystemCommand, Text};
use table::{Action, NON_ASCII_PRINTABLE, State, TABLE};

const ESCAPE: u8 = 0x1B;
const CANCEL: u8 = 0x18;
const SUBSTITUTE: u8 = 0x1A;
const BYTE_ORDER_MARK: &str = "\u{feff}";

/// What the parser hands its findings to. `intermediates` holds the private mark, if there is one, then the bytes
/// before the last.
pub(super) trait Commands {
    /// A run of characters with no code between them. It is never empty.
    fn print(&mut self, run: &str);
    /// One control character, also from U+0080 to U+009F.
    fn control(&mut self, code: u8);
    fn control_sequence(&mut self, parameters: &Parameters, intermediates: &[u8], last: u8);
    fn escape_sequence(&mut self, intermediates: &[u8], last: u8);
    /// Whether `system_command` does anything for this number. The text of any other is not kept.
    fn reads_command(&self, number: u32) -> bool;
    fn system_command(&mut self, number: u32, data: &str);
    /// The text of a `DCS $ q`.
    fn request_status(&mut self, setting: &str);
    /// A code or a control character is over, so there is no letter to repeat any more.
    fn end_sequence(&mut self);
}

/// The private mark and the bytes before the last one of a code. No code has more than two, so the third says that
/// there are too many, and the others are not kept.
#[derive(Default)]
struct Intermediates {
    bytes: [u8; 3],
    len: usize,
}

impl Intermediates {
    const fn push(&mut self, byte: u8) {
        if self.len < self.bytes.len() {
            self.bytes[self.len] = byte;
            self.len += 1;
        }
    }

    fn get(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

pub(super) struct Parser {
    state: State,
    parameters: Parameters,
    intermediates: Intermediates,
    system_command: SystemCommand,
    status_request: Text,
}

impl Parser {
    pub(super) fn new() -> Self {
        Self {
            state: State::Ground,
            parameters: Parameters::new(),
            intermediates: Intermediates::default(),
            system_command: SystemCommand::default(),
            status_request: Text::default(),
        }
    }

    /// Reads one piece of output. A code can go on in the next one.
    pub(super) fn advance(&mut self, commands: &mut impl Commands, text: &str) {
        // xterm takes these out before it reads anything, wherever they are.
        if memchr::memmem::find(text.as_bytes(), BYTE_ORDER_MARK.as_bytes()).is_some() {
            self.read(commands, &text.replace(BYTE_ORDER_MARK, ""));
        } else {
            self.read(commands, text);
        }
    }

    fn read(&mut self, commands: &mut impl Commands, text: &str) {
        let bytes = text.as_bytes();
        let mut index = 0;
        while let Some(&byte) = bytes.get(index) {
            if byte < CANCEL && self.state <= State::CsiIgnore {
                commands.control(byte);
                commands.end_sequence();
                index += 1;
                continue;
            }
            // xterm's bug, kept: from here on a control character ends the first part of the code, so a private mark
            // after it is one too many. The table would still take it.
            if byte == ESCAPE
                && self.state < State::OscString
                && bytes.get(index + 1) == Some(&b'[')
                && index + 2 < bytes.len()
            {
                index = self.read_control_sequence(commands, bytes, index + 2);
                continue;
            }

            let (code, length) = code_at(bytes, index);
            let step = TABLE[self.state as usize][usize::from(code)];
            let mut end = index + length;
            let mut next = step.next;
            match step.action {
                Action::Print => {
                    end = scan::end_of_run(bytes, end);
                    commands.print(&text[index..end]);
                }
                Action::Execute => {
                    commands.control(code);
                    commands.end_sequence();
                }
                // xterm's handler for an error does nothing either.
                Action::Ignore | Action::Error | Action::ApcStart | Action::ApcPut => {}
                Action::CsiDispatch => {
                    commands.control_sequence(&self.parameters, self.intermediates.get(), code);
                    commands.end_sequence();
                }
                Action::Param => self.read_parameter(code),
                Action::Collect => self.intermediates.push(code),
                Action::EscDispatch => {
                    commands.escape_sequence(self.intermediates.get(), code);
                    commands.end_sequence();
                }
                Action::Clear => self.clear(),
                Action::DcsHook => self
                    .status_request
                    .open(self.intermediates.get() == b"$" && code == b'q'),
                Action::DcsPut => {
                    // xterm's bug, kept: a DEL is taken here, and left out where a piece begins with it.
                    end = scan::end_of_string(bytes, end, |byte| {
                        matches!(byte, CANCEL | SUBSTITUTE | ESCAPE)
                    });
                    self.status_request.push(&text[index..end]);
                }
                Action::OscStart => self.system_command.open(),
                Action::OscPut => {
                    end = scan::end_of_string(bytes, end, |byte| byte < b' ');
                    self.system_command
                        .push(&text[index..end], |number| commands.reads_command(number));
                }
                Action::OscEnd | Action::DcsUnhook | Action::ApcEnd => {
                    if !matches!(code, CANCEL | SUBSTITUTE) {
                        self.end_string(commands, step.action);
                    }
                    if code == ESCAPE {
                        next = State::Escape;
                    }
                    self.clear();
                    commands.end_sequence();
                }
            }
            // An 8 bit code ends a string too, and has an action of its own.
            if next != self.state && matches!(self.state, State::OscString | State::DcsPassthrough)
            {
                self.system_command.close();
                self.status_request.close();
            }
            self.state = next;
            index = end;
        }
    }

    /// Reads a control sequence from after its `ESC [`, with no look at the table. Returns where it stopped: after the
    /// last byte, or at the first one the table has to decide on.
    fn read_control_sequence(
        &mut self,
        commands: &mut impl Commands,
        bytes: &[u8],
        start: usize,
    ) -> usize {
        self.clear();
        let mut index = start;
        if let Some(mark @ b'<'..=b'?') = bytes.get(index) {
            self.intermediates.push(*mark);
            index += 1;
        }
        while let Some(&byte) = bytes.get(index) {
            match byte {
                b'0'..=b';' => self.read_parameter(byte),
                b'@'..=b'~' => {
                    commands.control_sequence(&self.parameters, self.intermediates.get(), byte);
                    commands.end_sequence();
                    self.state = State::Ground;
                    return index + 1;
                }
                _ => break,
            }
            index += 1;
        }
        self.state = State::CsiParam;
        index
    }

    fn read_parameter(&mut self, byte: u8) {
        match byte {
            b';' => self.parameters.add_value(),
            b':' => self.parameters.add_part(),
            digit => self.parameters.add_digit(digit - b'0'),
        }
    }

    fn end_string(&self, commands: &mut impl Commands, action: Action) {
        match action {
            Action::OscEnd => {
                if let Some((number, data)) = self.system_command.get() {
                    commands.system_command(number, data);
                }
            }
            Action::DcsUnhook => {
                if let Some(setting) = self.status_request.get() {
                    commands.request_status(setting);
                }
            }
            _ => {}
        }
    }

    const fn clear(&mut self) {
        self.parameters.clear();
        self.intermediates.len = 0;
    }
}

/// The character at `index` as the table has it, and its length in bytes.
fn code_at(bytes: &[u8], index: usize) -> (u8, usize) {
    match bytes[index] {
        byte @ ..0x80 => (byte, 1),
        _ if scan::is_upper_control(bytes, index) => (bytes[index + 1], 2),
        ..0xE0 => (NON_ASCII_PRINTABLE, 2),
        0xE0..0xF0 => (NON_ASCII_PRINTABLE, 3),
        _ => (NON_ASCII_PRINTABLE, 4),
    }
}

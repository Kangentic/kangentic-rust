//! Splits output into characters and escape codes with `vte`, and hands them to the content.
//!
//! `vte` and xterm read a few rare inputs differently. This layer settles six of them the way xterm
//! does: 8 bit control codes, a code cut off by CAN or SUB, DEL in plain text, a control sequence
//! with too many intermediate bytes, a string that is too long, and byte order marks.

use std::borrow::Cow;
use std::mem;

use vte::{Params, Perform};

use super::terminal::{Arguments, Content};

const CANCEL: u8 = 0x18;
const SUBSTITUTE: u8 = 0x1A;
const DELETE: char = '\u{7f}';
/// The first byte, in UTF-8, of every code from U+0080 to U+00BF.
const UPPER_CONTROL_LEAD: u8 = 0xC2;
const MAX_INTERMEDIATES: usize = 2;
const BYTE_ORDER_MARK: &str = "\u{feff}";
/// xterm drops a string that is longer than this, in UTF-16 units.
const LONGEST_STRING: usize = 10_000_000;

pub(super) struct Parser {
    machine: vte::Parser,
    /// Characters since the last escape code, kept so the list's memory is used again.
    run: Vec<char>,
    /// The text of an open `DCS $ q`.
    status_request: Option<String>,
}

impl Parser {
    pub(super) fn new() -> Self {
        Self {
            machine: vte::Parser::new(),
            run: Vec::new(),
            status_request: None,
        }
    }

    pub(super) fn advance(&mut self, content: &mut Content, text: &str) {
        // xterm takes these out before it reads anything, wherever they are.
        let has_mark = memchr::memmem::find(text.as_bytes(), BYTE_ORDER_MARK.as_bytes()).is_some();
        let text = if has_mark {
            Cow::Owned(text.replace(BYTE_ORDER_MARK, ""))
        } else {
            Cow::Borrowed(text)
        };
        let bytes = text.as_bytes();
        let mut start = 0;
        for index in memchr::memchr3_iter(CANCEL, SUBSTITUTE, UPPER_CONTROL_LEAD, bytes) {
            let byte = bytes[index];
            if byte != UPPER_CONTROL_LEAD {
                self.feed(content, &bytes[start..index], false);
                self.feed(content, &[byte], true);
                start = index + 1;
            } else if let Some(code @ 0x80..=0x9F) = bytes.get(index + 1) {
                self.feed(content, &bytes[start..index], false);
                self.upper_control(content, *code);
                start = index + 2;
            }
        }
        self.feed(content, &bytes[start..], false);
    }

    fn upper_control(&mut self, content: &mut Content, code: u8) {
        match code {
            // Index, next line, tab set, the start of a string or a sequence, and the end of one.
            0x84 | 0x85 | 0x88 | 0x90 | 0x98 | 0x9B | 0x9D..=0x9F => {
                // They drop a string they land in. `vte` would take its ESC for the end of the string.
                self.feed(content, &[0x1B], true);
                self.feed(content, &[code - 0x40], false);
            }
            // The end of a string does nothing else, not even outside of one.
            0x9C => {
                self.feed(content, &[0x1B], false);
                self.feed(content, b"\\", true);
            }
            // xterm drops the others, and whatever code they land in.
            _ => self.feed(content, &[CANCEL], true),
        }
    }

    fn feed(&mut self, content: &mut Content, bytes: &[u8], cancelled: bool) {
        if bytes.is_empty() {
            return;
        }
        let mut handler = Handler {
            content,
            run: mem::take(&mut self.run),
            status_request: self.status_request.take(),
            cancelled,
        };
        self.machine.advance(&mut handler, bytes);
        handler.flush();
        self.run = handler.run;
        self.status_request = handler.status_request;
    }
}

struct Handler<'a> {
    content: &'a mut Content,
    run: Vec<char>,
    status_request: Option<String>,
    /// The byte being read cancels the code it is in.
    cancelled: bool,
}

impl Handler<'_> {
    fn flush(&mut self) {
        if !self.run.is_empty() {
            self.content.print(&self.run);
            self.run.clear();
        }
    }
}

impl Perform for Handler<'_> {
    fn print(&mut self, code: char) {
        if code == DELETE {
            self.flush();
        } else {
            self.run.push(code);
        }
    }

    fn execute(&mut self, byte: u8) {
        self.flush();
        self.content.control(byte);
        self.content.end_sequence();
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, last: char) {
        self.flush();
        // `ignore` is also set for too many arguments, and there xterm keeps the first ones.
        if !(ignore && intermediates.len() == MAX_INTERMEDIATES) {
            self.content
                .control_sequence(&Arguments::new(params.iter()), intermediates, last);
        }
        self.content.end_sequence();
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, last: u8) {
        self.flush();
        if self.cancelled {
            return;
        }
        self.content.escape_sequence(intermediates, last);
        self.content.end_sequence();
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        self.flush();
        if self.cancelled {
            return;
        }
        if let [number, data @ ..] = params
            && number.iter().all(u8::is_ascii_digit)
            && let Some(number) = str::from_utf8(number).ok().and_then(|number| number.parse().ok())
        {
            let data = data.join(&b';');
            let data = String::from_utf8_lossy(&data);
            if data.len() <= LONGEST_STRING || data.encode_utf16().count() <= LONGEST_STRING {
                self.content.system_command(number, &data);
            }
        }
        self.content.end_sequence();
    }

    fn hook(&mut self, _params: &Params, intermediates: &[u8], _ignore: bool, last: char) {
        self.flush();
        self.status_request = (intermediates == b"$" && last == 'q').then(String::new);
    }

    fn put(&mut self, byte: u8) {
        if let Some(request) = &mut self.status_request {
            request.push(char::from(byte));
            if request.len() > LONGEST_STRING {
                self.status_request = None;
            }
        }
    }

    fn unhook(&mut self) {
        let request = self.status_request.take();
        if self.cancelled {
            return;
        }
        if let Some(request) = request {
            self.content.request_status(&request);
        }
        self.content.end_sequence();
    }
}

//! Splits output into characters and escape codes with `vte`, and hands them to the content.
//!
//! `vte` and xterm read a few rare inputs differently. This layer settles four of them the way xterm
//! does: 8 bit control codes, a code cut off by CAN or SUB, DEL in plain text, and a control sequence
//! with too many intermediate bytes.

use std::mem;

use vte::{Params, Perform};

use super::terminal::{Arguments, Content};

const CANCEL: u8 = 0x18;
const SUBSTITUTE: u8 = 0x1A;
const DELETE: char = '\u{7f}';
/// The first byte, in UTF-8, of every code from U+0080 to U+00BF.
const UPPER_CONTROL_LEAD: u8 = 0xC2;
const MAX_INTERMEDIATES: usize = 2;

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
            0x84 | 0x85 | 0x88 | 0x90 | 0x98 | 0x9B..=0x9F => self.feed(content, &[0x1B, code - 0x40], false),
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
        self.content.escape_sequence(intermediates, last);
        self.content.end_sequence();
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        self.flush();
        if !self.cancelled
            && let [number, data @ ..] = params
            && number.iter().all(u8::is_ascii_digit)
            && let Some(number) = str::from_utf8(number).ok().and_then(|number| number.parse().ok())
        {
            self.content
                .system_command(number, &String::from_utf8_lossy(&data.join(&b';')));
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
        }
    }

    fn unhook(&mut self) {
        if let Some(request) = self.status_request.take()
            && !self.cancelled
        {
            self.content.request_status(&request);
        }
        self.content.end_sequence();
    }
}

//! What the parser hands over, compared with what xterm's own parser hands over.

use kangentic_port_fixtures::load;

use super::{Commands, Parameters, Parser};

/// Writes down each call in the words of `fixtures/parser.ts`.
#[derive(Default)]
struct Log {
    calls: Vec<String>,
    /// The lengths of the texts of OSC and DCS codes, in UTF-16 units.
    lengths: Vec<usize>,
    can_repeat: bool,
}

fn name(intermediates: &[u8], last: u8) -> String {
    let before = match intermediates {
        [_, _, _] => "too many ",
        some => str::from_utf8(some).unwrap(),
    };
    format!("{before}{}", char::from(last))
}

fn numbers(parameters: &Parameters) -> String {
    let texts: Vec<String> = (0..parameters.len())
        .map(|index| match parameters.parts(index) {
            [] => parameters.get(index).to_string(),
            parts => format!(
                "{},{}",
                parameters.get(index),
                serde_json::to_string(parts).unwrap()
            ),
        })
        .collect();
    format!("[{}]", texts.join(","))
}

impl Commands for Log {
    fn print(&mut self, run: &str) {
        self.calls.push(format!("print {} {run}", self.can_repeat));
        self.can_repeat = true;
    }

    fn control(&mut self, code: u8) {
        self.calls.push(format!("control {code}"));
    }

    fn control_sequence(&mut self, parameters: &Parameters, intermediates: &[u8], last: u8) {
        self.calls.push(format!(
            "csi {} {}",
            name(intermediates, last),
            numbers(parameters)
        ));
    }

    fn escape_sequence(&mut self, intermediates: &[u8], last: u8) {
        // xterm's parser takes the end of a string itself.
        if (intermediates, last) != (b"", b'\\') {
            self.calls
                .push(format!("esc {}", name(intermediates, last)));
        }
    }

    fn reads_command(&self, _number: u32) -> bool {
        true
    }

    fn system_command(&mut self, number: u32, data: &str) {
        self.lengths.push(data.encode_utf16().count());
        if number != u32::MAX {
            self.calls.push(format!("osc {number} {data}"));
        }
    }

    fn request_status(&mut self, setting: &str) {
        self.lengths.push(setting.encode_utf16().count());
        self.calls.push(format!("status {setting}"));
    }

    fn end_sequence(&mut self) {
        self.can_repeat = false;
    }
}

#[test]
fn hands_over_what_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "parser-calls") {
        let pieces: Vec<String> = case.argument(0);
        let mut log = Log::default();
        let mut parser = Parser::new();
        for piece in &pieces {
            parser.advance(&mut log, piece);
        }
        case.assert_returns(&log.calls);
    }
}

#[test]
fn drops_a_text_as_long_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "parser-lengths") {
        let (unit, count): (String, usize) = (case.argument(0), case.argument(1));
        let (start, end) = (unit.repeat(count / 2), unit.repeat(count - count / 2));
        let mut log = Log::default();
        let mut parser = Parser::new();
        for piece in [
            "\x1b]52;",
            &start,
            &end,
            "\x07\x1b]52;ab\x07",
            "\x1bP$q",
            &start,
            &end,
            "\x1b\\\x1bP$qabc\x1b\\",
        ] {
            parser.advance(&mut log, piece);
        }
        case.assert_returns(&log.lengths);
    }
}

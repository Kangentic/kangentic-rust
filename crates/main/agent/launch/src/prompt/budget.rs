//! How much of a prompt fits on a command line. `cmd.exe` takes 8,191 characters, and a `%` takes four of them.

/// The longest prompt the app puts on a command line.
pub const INLINE_PROMPT_BUDGET: usize = 7_000;

const PERCENT_ON_CMD: usize = 4;
const MARKER: [u16; 3] = [b'.' as u16; 3];

/// Which part of a text that is too long stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptPart {
    Start,
    End,
}

/// How long a text is once `cmd.exe` can read it: a `%` is written as four characters, and every backslash
/// before one is doubled.
#[must_use]
pub fn command_line_length(text: &str) -> usize {
    units_length(text.encode_utf16())
}

/// The same length, for sums that can go below 0.
pub(super) fn units_i64(text: &str) -> i64 {
    command_line_length(text) as i64
}

fn units_length(units: impl Iterator<Item = u16>) -> usize {
    let mut length = 0;
    let mut backslashes = 0;
    for unit in units {
        length += 1;
        if unit == u16::from(b'\\') {
            backslashes += 1;
            continue;
        }
        if unit == u16::from(b'%') {
            length += PERCENT_ON_CMD - 1 + backslashes;
        }
        backslashes = 0;
    }
    length
}

/// The text cut to `max_length` on the command line, with `...` where something is missing.
#[must_use]
pub fn fit_command_line(text: &str, max_length: usize, keep: KeptPart) -> String {
    if command_line_length(text) <= max_length {
        return text.to_owned();
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let cut = |at: usize| match keep {
        KeptPart::Start => units[..at].iter().chain(&MARKER).copied(),
        KeptPart::End => MARKER.iter().chain(&units[at..]).copied(),
    };
    let fits = |at: usize| units_length(cut(at)) <= max_length;
    // At one end of the text nothing is kept. That always counts as fitting, even for a room too small
    // for the marker.
    let (mut fitting, mut too_long) = match keep {
        KeptPart::Start => (0, units.len()),
        KeptPart::End => (units.len(), 0),
    };
    while fitting.abs_diff(too_long) > 1 {
        let middle = fitting.midpoint(too_long);
        if fits(middle) {
            fitting = middle;
        } else {
            too_long = middle;
        }
    }
    let kept: Vec<u16> = cut(fitting).collect();
    String::from_utf16_lossy(&kept)
}

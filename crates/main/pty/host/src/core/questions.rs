//! The questions that programs ask their terminal, for a console that hands them on.
//!
//! The console built into Windows answers most questions itself, and drops the ones about colors. The newer one hands
//! every question on, and some it asks itself: where the cursor is, after each new size. A window would answer, but none
//! has to be open, and one that opens later reads the question again. So the host cuts them out of the output and
//! answers from its own screen, which gives the answers of a window.
//!
//! A question about colors is cut out too and gets no answer, as with the built-in console. The question for the
//! terminal's name stays in the output, because no window answers it (`.claude/rules/xterm-query-replies.md`).

/// The longest question. Text that could still become one is held back up to here.
const LONGEST: usize = 48;

/// The same for a question about colors, which can name the whole palette. Any other text shows itself at its first
/// letter, so nothing else is ever held back that long.
const LONGEST_OF_COLORS: usize = 2_048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part<'a> {
    Text(&'a str),
    Question(&'a str),
}

/// What stands at an escape character.
enum Found {
    /// This many bytes.
    Question(usize),
    Other,
    /// The text ends too early to tell.
    Unfinished,
}

/// Cuts the output of one terminal.
#[derive(Debug, Default)]
pub(super) struct Questions {
    /// The end of what came last, when it can be the beginning of a question.
    held: String,
}

impl Questions {
    /// Gives the parts of the output in their order.
    pub(super) fn cut(&mut self, output: &str, mut give: impl FnMut(Part<'_>)) {
        let joined;
        let output = if self.held.is_empty() {
            output
        } else {
            joined = std::mem::take(&mut self.held) + output;
            &joined
        };
        let (mut given, mut from) = (0, 0);
        while let Some(found) = output[from..].find('\x1b') {
            let start = from + found;
            let length = match look_at(&output[start..]) {
                Found::Other => {
                    from = start + 1;
                    continue;
                }
                Found::Question(length) => Some(length),
                Found::Unfinished => None,
            };
            if given < start {
                give(Part::Text(&output[given..start]));
            }
            let Some(length) = length else {
                output[start..].clone_into(&mut self.held);
                return;
            };
            let end = start + length;
            give(Part::Question(&output[start..end]));
            (given, from) = (end, end);
        }
        if given < output.len() {
            give(Part::Text(&output[given..]));
        }
    }

    /// What was held back, for a terminal that has ended.
    pub(super) fn rest(&mut self) -> String {
        std::mem::take(&mut self.held)
    }
}

/// `text` starts with an escape character.
fn look_at(text: &str) -> Found {
    let bytes = text.as_bytes();
    let (found, longest) = match bytes.get(1) {
        None => (Found::Unfinished, LONGEST),
        Some(b'[') => (control(&bytes[2..]), LONGEST),
        Some(b']') => (color(&bytes[2..]), LONGEST_OF_COLORS),
        Some(b'P') => (setting(&bytes[2..]), LONGEST),
        Some(_) => (Found::Other, LONGEST),
    };
    match found {
        Found::Unfinished if text.len() >= longest => Found::Other,
        found => found,
    }
}

/// The first number of a code, as the emulator reads it: `06` and `6;1` are 6, and none is 0. `None` when something
/// else than numbers stands there.
fn first_number(numbers: &[u8]) -> Option<&[u8]> {
    let is_number = |byte: &u8| byte.is_ascii_digit() || matches!(byte, b';' | b':');
    if !numbers.iter().all(is_number) {
        return None;
    }
    let first = numbers.split(|byte| !byte.is_ascii_digit()).next()?;
    let zeros = first.iter().take_while(|digit| **digit == b'0').count();
    Some(&first[zeros..])
}

/// After `ESC [`: what kind of terminal it is, how it is, where the cursor is, whether a mode is on.
fn control(bytes: &[u8]) -> Found {
    let Some(end) = bytes.iter().position(|byte| !matches!(byte, 0x20..=0x3f)) else {
        return Found::Unfinished;
    };
    let (kind, numbers) = match &bytes[..end] {
        [kind @ (b'?' | b'>'), numbers @ ..] => (Some(kind), numbers),
        numbers => (None, numbers),
    };
    let is_question = match (kind, bytes[end]) {
        (None | Some(b'>'), b'c') => first_number(numbers) == Some(b""),
        (None, b'n') => matches!(first_number(numbers), Some(b"5" | b"6")),
        (Some(b'?'), b'n') => first_number(numbers) == Some(b"6"),
        (None | Some(b'?'), b'p') => numbers
            .strip_suffix(b"$")
            .is_some_and(|numbers| first_number(numbers).is_some()),
        _ => false,
    };
    if is_question {
        Found::Question("\x1b[".len() + end + 1)
    } else {
        Found::Other
    }
}

/// After `ESC ]`: the color of the text, the background, the cursor, or one of the palette.
fn color(bytes: &[u8]) -> Found {
    let is_part = |byte: &u8| byte.is_ascii_digit() || matches!(byte, b';' | b'?');
    let end = bytes.iter().position(|byte| !is_part(byte));
    let asked = &bytes[..end.unwrap_or(bytes.len())];
    let starts = |number: &[u8]| {
        let length = asked.len().min(number.len());
        asked[..length] == number[..length]
    };
    if ![&b"4;"[..], b"10;", b"11;", b"12;"].into_iter().any(starts) {
        return Found::Other;
    }
    let Some(end) = end else {
        return Found::Unfinished;
    };
    match ending(&bytes[end..]) {
        Found::Question(length) if asked.contains(&b'?') => {
            Found::Question("\x1b]".len() + end + length)
        }
        Found::Unfinished if asked.contains(&b'?') => Found::Unfinished,
        _ => Found::Other,
    }
}

/// After `ESC P`: how something is set, as in `$qm`.
fn setting(bytes: &[u8]) -> Found {
    const START: &[u8] = b"$q";
    let length = bytes.len().min(START.len());
    if bytes[..length] != START[..length] {
        return Found::Other;
    }
    let Some(end) = bytes.iter().position(|byte| !matches!(byte, b' '..=b'~')) else {
        return Found::Unfinished;
    };
    match ending(&bytes[end..]) {
        Found::Question(length) => Found::Question("\x1bP".len() + end + length),
        found => found,
    }
}

/// How a text inside a code ends: with a bell, or with `ESC \`.
fn ending(bytes: &[u8]) -> Found {
    match bytes {
        [0x07, ..] => Found::Question(1),
        [0x1b, b'\\', ..] => Found::Question(2),
        [0x1b] => Found::Unfinished,
        _ => Found::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text that is left, and the questions with where they stood in it.
    fn play<'a>(pieces: impl IntoIterator<Item = &'a str>) -> (String, Vec<(usize, String)>) {
        let mut questions = Questions::default();
        let (mut text, mut asked) = (String::new(), Vec::new());
        for piece in pieces {
            questions.cut(piece, |part| match part {
                Part::Text(part) => text.push_str(part),
                Part::Question(question) => asked.push((text.len(), question.to_owned())),
            });
        }
        text.push_str(&questions.rest());
        (text, asked)
    }

    const ASKED: [&str; 24] = [
        "\x1b[c",
        "\x1b[0c",
        "\x1b[>c",
        "\x1b[>0c",
        "\x1b[5n",
        "\x1b[6n",
        "\x1b[?6n",
        "\x1b[?2026$p",
        "\x1b[20$p",
        "\x1b]10;?\x07",
        "\x1b]11;?\x1b\\",
        "\x1b]12;?\x07",
        "\x1b]4;1;?\x07",
        "\x1b]10;?;?\x07",
        "\x1bP$qm\x1b\\",
        "\x1bP$q q\x1b\\",
        "\x1bP$q\"p\x1b\\",
        // Other ways to write them, which the emulator answers too.
        "\x1b[00c",
        "\x1b[>0;0c",
        "\x1b[06n",
        "\x1b[6;1n",
        "\x1b[?06n",
        "\x1b[?2026;1$p",
        "\x1b[$p",
    ];

    /// The last three are asked, and no window answers them.
    const NOT_ASKED: [&str; 24] = [
        // A third kind of terminal, which no window answers either.
        "\x1b[=c",
        "\x1b[1;1H",
        "\x1b[2J",
        "\x1b[?1049h",
        "\x1b[?2026h",
        "\x1b[!p",
        "\x1b[31;1m",
        "\x1b[1;1R",
        "\x1b[?1;2c",
        "\x1b[1c",
        "\x1b[?c",
        "\x1b[60n",
        "\x1b7",
        "\x1b\\",
        "\x1b]0;a title\x07",
        "\x1b]4;1;rgb:00/00/00\x07",
        "\x1b]11;#102030\x07",
        "\x1b]104\x07",
        "\x1b]52;c;?\x07",
        "\x1b]133;A\x07",
        "\x1bPtmux;x\x1b\\",
        "\x1b[>0q",
        "\x1b[?u",
        "\x1b[?996n",
    ];

    #[test]
    fn a_question_is_cut_out_wherever_the_output_is_cut() {
        for question in ASKED {
            let printed = format!("one{question}é\x1b[0m");
            let cuts = (0..=printed.len()).filter(|cut| printed.is_char_boundary(*cut));
            for cut in cuts {
                let (first, second) = printed.split_at(cut);
                let expected = ("oneé\x1b[0m".to_owned(), vec![(3, question.to_owned())]);
                assert_eq!(play([first, second]), expected, "cut at {cut}");
            }
            let letters: Vec<String> = printed.chars().map(String::from).collect();
            assert_eq!(
                play(letters.iter().map(String::as_str)).1.len(),
                1,
                "{question:?}"
            );
        }
    }

    #[test]
    fn everything_else_goes_through_wherever_the_output_is_cut() {
        for code in NOT_ASKED {
            let printed = format!("one{code}two");
            for cut in 0..=printed.len() {
                let (first, second) = printed.split_at(cut);
                assert_eq!(
                    play([first, second]),
                    (printed.clone(), Vec::new()),
                    "cut at {cut}"
                );
            }
        }
    }

    #[test]
    fn a_question_for_the_whole_palette_is_cut_out_in_two_pieces_too() {
        let colors: String = (0..256).map(|color| format!(";{color};?")).collect();
        let question = format!("\x1b]4{colors}\x07");
        for cut in [47, 48, 49, 1_000, question.len() - 1] {
            let (first, second) = question.split_at(cut);
            let expected = (String::new(), vec![(0, question.clone())]);
            assert_eq!(play([first, second]), expected, "cut at {cut}");
        }
    }

    #[test]
    fn each_question_is_given_at_its_place() {
        let (text, asked) = play(["a\x1b[6nbc\x1b[6n\x1b[c", "d"]);
        assert_eq!(text, "abcd");
        let places: Vec<usize> = asked.iter().map(|(place, _)| *place).collect();
        assert_eq!(places, [1, 3, 3]);
    }

    #[test]
    fn only_the_beginning_of_a_question_is_held_back() {
        let mut questions = Questions::default();
        for (printed, held) in [
            ("prompt> ", ""),
            ("\x1b", "\x1b"),
            ("[31m", ""),
            ("\x1b]0;a long title", ""),
        ] {
            questions.cut(printed, |_| {});
            assert_eq!(questions.held, held, "after {printed:?}");
        }
        let endless = format!("\x1b[{}", "1;".repeat(LONGEST));
        questions.cut(&endless, |_| {});
        assert_eq!(questions.held, "");
    }
}

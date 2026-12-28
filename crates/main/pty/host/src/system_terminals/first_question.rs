//! The question that the newer Windows console asks before it does anything else.
//!
//! It wants to know what kind of terminal shows it, and holds the program back until somebody says so: for three
//! seconds when nobody does. No window is there yet, so the answer comes from here, and the question goes no further.
//! A window that writes the output later would give the same answer a second time, into the program.

const QUESTION: &[u8] = b"\x1b[c";

/// What `terminal-view` says to it, and xterm.js in the original.
#[cfg(windows)]
pub const ANSWER: &str = "\x1b[?1;2c";

/// Looks for the question in what a console prints first.
#[derive(Debug, Default)]
pub struct FirstQuestion {
    is_found: bool,
    /// The last bytes, when they can be the question's beginning.
    held: Vec<u8>,
}

impl FirstQuestion {
    /// The output without the question, and whether the question was in it. That is true once at most.
    pub fn take_out(&mut self, output: Vec<u8>) -> (Vec<u8>, bool) {
        if self.is_found {
            return (output, false);
        }
        let mut output = if self.held.is_empty() {
            output
        } else {
            [std::mem::take(&mut self.held), output].concat()
        };
        let place = output
            .windows(QUESTION.len())
            .position(|part| part == QUESTION);
        if let Some(place) = place {
            self.is_found = true;
            output.drain(place..place + QUESTION.len());
            return (output, true);
        }
        let begun = (1..QUESTION.len())
            .rev()
            .find(|length| output.ends_with(&QUESTION[..*length]));
        self.held = output.split_off(output.len() - begun.unwrap_or(0));
        (output, false)
    }

    /// What was held back, for a console that ended before it said more.
    pub fn rest(self) -> Vec<u8> {
        self.held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What comes out of these pieces, and after which of them the question was answered.
    fn play(pieces: &[&[u8]]) -> (Vec<u8>, Vec<usize>) {
        let mut question = FirstQuestion::default();
        let (mut output, mut answers) = (Vec::new(), Vec::new());
        for (index, piece) in pieces.iter().enumerate() {
            let (shown, is_asked) = question.take_out(piece.to_vec());
            output.extend(shown);
            if is_asked {
                answers.push(index);
            }
        }
        output.extend(question.rest());
        (output, answers)
    }

    #[test]
    fn the_question_is_taken_out_however_it_is_cut() {
        let printed = b"\x1b[?9001h\x1b[c\x1b[?1004hPS> ";
        for cut in 0..=printed.len() {
            let (first, second) = printed.split_at(cut);
            let (output, answers) = play(&[first, second]);
            assert_eq!(output, b"\x1b[?9001h\x1b[?1004hPS> ", "cut at {cut}");
            assert_eq!(answers.len(), 1, "cut at {cut}");
        }
        let one_by_one: Vec<&[u8]> = printed.chunks(1).collect();
        assert_eq!(play(&one_by_one).0, b"\x1b[?9001h\x1b[?1004hPS> ");
    }

    #[test]
    fn only_the_first_one_is_the_consoles_own() {
        let (output, answers) = play(&[b"\x1b[c", b"a\x1b[c", b"\x1b[cb"]);
        assert_eq!(output, b"a\x1b[c\x1b[cb");
        assert_eq!(answers, [0]);
    }

    #[test]
    fn nothing_is_lost_without_a_question() {
        let (output, answers) = play(&[b"one\x1b", b"[31mtwo\x1b[", b"0m", b"\x1b["]);
        assert_eq!(output, b"one\x1b[31mtwo\x1b[0m\x1b[");
        assert!(answers.is_empty());
    }
}

//! What a worker printed goes into the report of its end. The words of a panic can quote what a user wrote, so only the place
//! in the code stays of them.

const PANICKED: &str = " panicked at ";
/// `Outbox::crash` of the terminals' program, which writes the place on the next line.
const HOST_ENDS: &str = "uncaught exception; the host exits:";
/// The words can be of many lines. After them comes one of these, or the output ends.
const AFTER: [&str; 3] = ["note: run with ", "stack backtrace:", "    at "];

pub fn without_panic_words(text: &str) -> String {
    let mut kept = Vec::new();
    let mut is_in_words = false;
    for line in text.lines() {
        if let Some(line) = without_words(line) {
            kept.push(line);
            is_in_words = true;
        } else if !is_in_words || AFTER.iter().any(|start| line.starts_with(start)) {
            kept.push(line);
            is_in_words = false;
        }
    }
    kept.join("\n")
}

/// The line up to its place, when it is one that begins such words.
fn without_words(line: &str) -> Option<&str> {
    if let Some(at) = line.find(HOST_ENDS) {
        return Some(&line[..at + HOST_ENDS.len()]);
    }
    let start = line.find(PANICKED)? + PANICKED.len();
    Some(&line[..start + place_length(&line[start..])])
}

/// The length of `crates/app/src/main.rs:12:5`. Zero when there is none, so that nothing unknown stays.
fn place_length(text: &str) -> usize {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    for (at, _) in text.match_indices(".rs:") {
        let line_at = at + ".rs:".len();
        let line = digits(&text[line_at..]);
        let column_at = line_at + line + 1;
        if line > 0 && text[line_at + line..].starts_with(':') {
            let column = digits(&text[column_at..]);
            if column > 0 {
                return column_at + column;
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_place_of_a_panic_stays() {
        for (text, expected) in [
            ("[worker] ready\nslow", "[worker] ready\nslow"),
            (
                "before\n\nthread 'main' (12) panicked at crates/app/src/main.rs:12:5:\nno title\nof two lines\nnote: run with `RUST_BACKTRACE=1`\nafter",
                "before\n\nthread 'main' (12) panicked at crates/app/src/main.rs:12:5\nnote: run with `RUST_BACKTRACE=1`\nafter",
            ),
            (
                "[pty-host] thread x panicked at a b/c.rs:1:2: a title:3:4",
                "[pty-host] thread x panicked at a b/c.rs:1:2",
            ),
            (
                "[pty-host] uncaught exception; the host exits: Error: a title\nand more\n    at c.rs:1:2",
                "[pty-host] uncaught exception; the host exits:\n    at c.rs:1:2",
            ),
            ("thread 'x' panicked at a title", "thread 'x' panicked at "),
            ("thread 'x' panicked at é.rs:9", "thread 'x' panicked at "),
            ("thread 'x' panicked at a.rs:9:é", "thread 'x' panicked at "),
            (
                "thread 'x' panicked at a.rs:1:2:\none\nthread 'y' panicked at b.rs:3:4:\ntwo",
                "thread 'x' panicked at a.rs:1:2\nthread 'y' panicked at b.rs:3:4",
            ),
        ] {
            assert_eq!(without_panic_words(text), expected, "{text}");
        }
    }
}

//! `terminal-input-content.ts`: whether what a terminal sends is the user's, or its own answer to a question
//! of the program in it.

/// The final bytes of the reports a terminal sends by itself: attributes, cursor, status, modes, size, focus.
const REPORT_FINALS: [char; 7] = ['c', 'R', 'n', 'y', 't', 'I', 'O'];

/// `writeCarriesUserContent(data)`: whether anything in it was typed or pasted. Reports and mouse moves are
/// not.
#[must_use]
pub fn write_carries_user_content(data: &str) -> bool {
    let mut rest = data;
    while !rest.is_empty() {
        match after_report(rest) {
            Some(after) => rest = after,
            None => return true,
        }
    }
    false
}

/// What follows the report the text starts with, or `None` when it starts with something else.
fn after_report(text: &str) -> Option<&str> {
    let mut characters = text.strip_prefix('\x1b')?.chars();
    let kind = characters.next()?;
    let inside = characters.as_str();
    match kind {
        '[' => {
            let end = inside.find(|character| ('@'..='~').contains(&character))?;
            let (body, tail) = inside.split_at(end);
            let mut tail = tail.chars();
            let last = tail.next()?;
            if last == 'M' && body.is_empty() {
                return Some(after_units(tail.as_str(), 3));
            }
            let is_mouse = body.starts_with('<') && matches!(last, 'M' | 'm');
            (is_mouse || REPORT_FINALS.contains(&last)).then_some(tail.as_str())
        }
        ']' | 'P' | '_' | '^' | 'X' => {
            let bell = inside.find('\x07').map(|at| (at, 1));
            let terminator = inside.find("\x1b\\").map(|at| (at, 2));
            let (at, length) = bell.into_iter().chain(terminator).min()?;
            Some(&inside[at + length..])
        }
        _ => None,
    }
}

/// The text after its first few UTF-16 units. Half a character counts as one, and is there to be read.
fn after_units(text: &str, units: usize) -> &str {
    let mut left = units;
    let mut characters = text.chars();
    while left > 0 {
        let before = characters.as_str();
        match characters.next() {
            Some(character) if character.len_utf16() <= left => left -= character.len_utf16(),
            Some(_) => return before,
            None => return "",
        }
    }
    characters.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_the_user_typed_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "user-content") {
            case.assert_returns(&write_carries_user_content(&case.argument::<String>(0)));
        }
    }
}

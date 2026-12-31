//! What the text of a terminal says, whatever the terminal did to it.

/// The text without the commands to the terminal and without any space, because a long line can be broken anywhere. A text that is looked
/// for in it has to lose its spaces too.
pub fn flat(text: &str) -> String {
    let mut flat = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            if !letter.is_whitespace() {
                flat.push(letter);
            }
            continue;
        }
        match letters.next() {
            // A title or a link goes on to a bell, or to an escape and a backslash.
            Some(']') => {
                while let Some(letter) = letters.next() {
                    if letter == '\u{1b}' {
                        letters.next();
                    }
                    if letter == '\u{7}' || letter == '\u{1b}' {
                        break;
                    }
                }
            }
            Some('[') => {
                while letters
                    .next_if(|letter| (' '..='?').contains(letter))
                    .is_some()
                {}
                letters.next();
            }
            // Such as the choice of an alphabet, which has one letter more.
            Some(' '..='/') => {
                while letters
                    .next_if(|letter| (' '..='/').contains(letter))
                    .is_some()
                {}
                letters.next();
            }
            _ => {}
        }
    }
    flat
}

/// The id behind the first such marker of a mock.
pub fn id_after(text: &str, marker: &str) -> Option<String> {
    let (_, rest) = text.split_once(marker)?;
    let is_part = |letter: &char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_');
    let id: String = rest.chars().take_while(is_part).collect();
    Some(id).filter(|id| !id.is_empty())
}

/// The conversation behind each such marker. In a flat text the next word begins right after it, so its length says where it ends.
pub fn conversations(text: &str, marker: &str) -> Vec<String> {
    const LENGTH: usize = 36;
    let is_part = |letter: char| letter.is_ascii_hexdigit() || letter == '-';
    text.match_indices(marker)
        .filter_map(|(place, _)| text[place + marker.len()..].get(..LENGTH))
        .filter(|id| id.chars().all(is_part))
        .map(ToOwned::to_owned)
        .collect()
}

/// Holds the three above, because a wrong one makes a test look at nothing.
pub fn prove() {
    let id = "0f8fad5b-d9cb-469f-a165-70867728950e";
    let shown = format!(
        "\u{1b}]0;a title\u{7}\u{1b}]8;;link\u{1b}\\\u{1b}[?25l\u{1b}(B\u{1b}[1;32mMOCK:{}\r\n{}\u{1b}[0m\r\nnext word\u{1b}7",
        &id[..20],
        &id[20..]
    );
    assert_eq!(flat(&shown), format!("MOCK:{id}nextword"));
    assert_eq!(conversations(&flat(&shown), "MOCK:"), [id]);
    assert_eq!(conversations("MOCK:short", "MOCK:"), [""; 0]);
    assert_eq!(
        id_after("a MOCK:session_1-b\r\n", "MOCK:").as_deref(),
        Some("session_1-b")
    );
    assert_eq!(id_after("MOCK:\r\n", "MOCK:"), None);
}

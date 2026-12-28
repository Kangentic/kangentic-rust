//! The names of priorities. The app stores its own in English and shows them in the reader's language.

use kangentic_i18n::{Message, msg, t};

const SEEDED_PRIORITIES: [(&str, Message); 5] = [
    ("None", msg!("None", context: "priority")),
    ("Low", msg!("Low", context: "priority")),
    ("Medium", msg!("Medium", context: "priority")),
    ("High", msg!("High", context: "priority")),
    ("Urgent", msg!("Urgent", context: "priority")),
];

/// Stands for the number while the translated text is taken apart.
const NUMBER_SENTINEL: &str = "\u{1}";

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn numbered(number: &str) -> String {
    t!("Priority {number}", context: "priority", number = number)
}

/// A stored name as it is shown. A name the user wrote stays as it is.
#[must_use]
pub fn display_priority_label(label: &str) -> String {
    if let Some((_, message)) = SEEDED_PRIORITIES
        .iter()
        .find(|(stored, _)| *stored == label)
    {
        return message.show();
    }
    match label
        .strip_prefix("Priority ")
        .filter(|number| is_number(number))
    {
        Some(number) => numbered(number),
        None => label.to_owned(),
    }
}

/// What the user typed, as it is stored: English when it is one of the app's own names.
#[must_use]
pub fn stored_priority_label(input: &str) -> String {
    if let Some((stored, _)) = SEEDED_PRIORITIES
        .iter()
        .find(|(_, message)| message.show() == input)
    {
        return (*stored).to_owned();
    }
    let shown = numbered(NUMBER_SENTINEL);
    let number = shown
        .split_once(NUMBER_SENTINEL)
        .and_then(|(before, after)| {
            let number = input.strip_prefix(before)?.strip_suffix(after)?;
            is_number(number).then_some(number)
        });
    number.map_or_else(|| input.to_owned(), |number| format!("Priority {number}"))
}

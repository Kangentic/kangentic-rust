//! The part of the PO format Lingui writes: `msgctxt`, `msgid` and one `msgstr`, each quoted over
//! one line or several. Comments and flags are skipped. A `fuzzy` text shows like any other.

#[derive(Debug, Default)]
pub struct Entry {
    pub message: String,
    pub context: String,
    /// Empty while nobody has translated it.
    pub translation: String,
}

#[derive(Debug, thiserror::Error)]
#[error("line {line}: {problem}")]
pub struct PoError {
    line: usize,
    problem: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Context,
    Message,
    Translation,
}

/// Every message of a file. The header, which has an empty `msgid`, is left out.
pub fn parse(text: &str) -> Result<Vec<Entry>, PoError> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut field = Field::Translation;
    for (index, line) in text.lines().enumerate() {
        let failed = |problem| PoError {
            line: index + 1,
            problem,
        };
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (next, quoted) = if let Some(rest) = line.strip_prefix("msgctxt ") {
            (Field::Context, rest)
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            (Field::Message, rest)
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            (Field::Translation, rest)
        } else if line.starts_with('"') {
            (field, line)
        } else {
            return Err(failed("expected msgctxt, msgid, msgstr or a quoted text"));
        };
        // An entry begins at its context, or at its text when it has none.
        if field == Field::Translation && next != Field::Translation {
            entries.push(Entry::default());
        }
        field = next;
        let part = unquote(quoted).ok_or_else(|| failed("not a quoted text"))?;
        let entry = entries
            .last_mut()
            .ok_or_else(|| failed("a translation with no msgid"))?;
        match field {
            Field::Context => entry.context.push_str(&part),
            Field::Message => entry.message.push_str(&part),
            Field::Translation => entry.translation.push_str(&part),
        }
    }
    entries.retain(|entry| !entry.message.is_empty());
    Ok(entries)
}

fn unquote(quoted: &str) -> Option<String> {
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let mut text = String::with_capacity(inner.len());
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        text.push(match character {
            '"' => return None,
            '\\' => match characters.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                escaped @ ('"' | '\\') => escaped,
                _ => return None,
            },
            other => other,
        });
    }
    Some(text)
}

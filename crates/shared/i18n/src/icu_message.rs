//! Takes a message apart the way `@messageformat/parser` and Lingui's `compileMessage` do together.
//!
//! The build script includes this file too, and parses every message of every language with it. So
//! what no catalog uses is an error here and not a feature: `selectordinal`, a plural `offset`, a
//! format after a name (`{when, date}`), and Lingui's own `\u0041` and `\x41` escapes. So is what the
//! original reads and a translator hardly means: braces with no name in them (`{}`), the same case
//! twice, a plural or select with no `other`, and a name with anything but letters, digits and `_`.

use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq)]
pub enum Part<'message> {
    Text(Cow<'message, str>),
    /// `#`: the number of the plural right around it.
    Count,
    /// `{name}`
    Value(&'message str),
    /// `{name, plural, =1 {...} other {...}}`, with `=1` kept as `1`.
    Plural {
        name: &'message str,
        cases: Vec<(&'message str, Vec<Part<'message>>)>,
    },
    /// `{name, select, open {...} other {...}}`
    Select {
        name: &'message str,
        cases: Vec<(&'message str, Vec<Part<'message>>)>,
    },
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MessageError {
    #[error("the message ends inside a placeholder")]
    Unfinished,
    #[error("cannot read the message from `{0}`")]
    Syntax(String),
    #[error("`{0}` is not a plural form")]
    PluralForm(String),
    #[error("the case `{0}` comes twice")]
    CaseTwice(String),
    #[error("a plural or select needs the case `other`")]
    NoOther,
    #[error("escapes such as \\u0041 are not supported")]
    Escape,
}

/// Which `#` a body reads as a count.
#[derive(Clone, Copy, PartialEq)]
enum Body {
    Root,
    /// Inside a select that no plural is around.
    Select,
    Plural,
    /// Lingui looks only at the innermost plural or select, while the parser before it remembers the
    /// plural further out. So `#` splits the text here and is then shown as it stands.
    SelectInPlural,
}

pub fn parse(message: &str) -> Result<Vec<Part<'_>>, MessageError> {
    if has_escape(message) {
        return Err(MessageError::Escape);
    }
    let mut parser = Parser { rest: message };
    parser.body(Body::Root)
}

fn has_escape(message: &str) -> bool {
    message.match_indices('\\').any(|(index, _)| {
        let after = &message.as_bytes()[index + 1..];
        let digits = match after.first() {
            Some(b'u') => 4,
            Some(b'x') => 2,
            _ => return false,
        };
        after
            .get(1..=digits)
            .is_some_and(|code| code.iter().all(u8::is_ascii_hexdigit))
    })
}

struct Parser<'message> {
    rest: &'message str,
}

impl<'message> Parser<'message> {
    fn body(&mut self, body: Body) -> Result<Vec<Part<'message>>, MessageError> {
        let in_plural = matches!(body, Body::Plural | Body::SelectInPlural);
        let mut parts = Vec::new();
        let mut text: Option<Cow<'message, str>> = None;
        loop {
            let Some(first) = self.rest.chars().next() else {
                if body != Body::Root {
                    return Err(MessageError::Unfinished);
                }
                break;
            };
            match first {
                '{' => {
                    end_text(&mut parts, &mut text, body);
                    parts.push(self.placeholder(in_plural)?);
                }
                '#' if in_plural => {
                    end_text(&mut parts, &mut text, body);
                    self.rest = &self.rest[1..];
                    parts.push(if body == Body::Plural {
                        Part::Count
                    } else {
                        Part::Text("#".into())
                    });
                }
                '}' if body != Body::Root => {
                    self.rest = &self.rest[1..];
                    break;
                }
                _ => {
                    let piece = self.text(first, in_plural)?;
                    match &mut text {
                        Some(text) => text.to_mut().push_str(&piece),
                        None => text = Some(piece),
                    }
                }
            }
        }
        end_text(&mut parts, &mut text, body);
        Ok(parts)
    }

    /// A run of plain text, `''`, or a quoted `'{...}'`.
    fn text(&mut self, first: char, in_plural: bool) -> Result<Cow<'message, str>, MessageError> {
        if first == '\'' {
            if let Some(rest) = self.rest.strip_prefix("''") {
                self.rest = rest;
                return Ok("'".into());
            }
            if let Some(end) = quoted_end(self.rest) {
                let (source, rest) = self.rest.split_at(end);
                self.rest = rest;
                let inner = &source[1..end - 1];
                // Outside a plural `#` needs no quotes, so quotes around it are text.
                if !in_plural && inner.starts_with('#') {
                    if inner.contains('{') {
                        return Err(MessageError::Syntax(source.to_owned()));
                    }
                    return Ok(source.into());
                }
                return Ok(inner.replace("''", "'").into());
            }
        }
        let start = first.len_utf8();
        let end = self.rest[start..]
            .find(['{', '}', '#', '\''])
            .map_or(self.rest.len(), |end| start + end);
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        Ok(text.into())
    }

    /// `{name}`, `{name, plural, ...}` or `{name, select, ...}`, from the opening brace.
    fn placeholder(&mut self, in_plural: bool) -> Result<Part<'message>, MessageError> {
        let start = self.rest;
        self.rest = self.rest[1..].trim_start();
        let name = self.word().ok_or_else(|| syntax(start))?;
        if self.take('}') {
            return Ok(Part::Value(name));
        }
        let kind = self.take(',').then(|| self.word()).flatten();
        let (Some(kind @ ("plural" | "select")), true) = (kind, self.take(',')) else {
            return Err(syntax(start));
        };
        let body = match (kind, in_plural) {
            ("plural", _) => Body::Plural,
            (_, true) => Body::SelectInPlural,
            _ => Body::Select,
        };
        let mut cases: Vec<(&str, Vec<Part<'_>>)> = Vec::new();
        while !self.take('}') {
            if self.rest.is_empty() {
                return Err(MessageError::Unfinished);
            }
            let at = self.rest;
            // No white space may follow the `=`.
            let exact = kind == "plural" && self.rest.starts_with('=');
            if exact {
                self.rest = &self.rest[1..];
            }
            let key = self.word().ok_or_else(|| syntax(at))?;
            let known = if exact {
                key.bytes().all(|digit| digit.is_ascii_digit())
            } else {
                kind == "select" || matches!(key, "zero" | "one" | "two" | "few" | "many" | "other")
            };
            if !known {
                return Err(MessageError::PluralForm(key.to_owned()));
            }
            if cases.iter().any(|(earlier, _)| *earlier == key) {
                return Err(MessageError::CaseTwice(key.to_owned()));
            }
            if !self.rest.starts_with('{') {
                return Err(syntax(at));
            }
            self.rest = &self.rest[1..];
            cases.push((key, self.body(body)?));
            self.rest = self.rest.trim_start();
        }
        if !cases.iter().any(|(key, _)| *key == "other") {
            return Err(MessageError::NoOther);
        }
        Ok(if kind == "plural" {
            Part::Plural { name, cases }
        } else {
            Part::Select { name, cases }
        })
    }

    /// A name, and the white space after it.
    fn word(&mut self) -> Option<&'message str> {
        let end = self
            .rest
            .find(|character: char| !character.is_alphanumeric() && character != '_')
            .unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest.trim_start();
        (!word.is_empty()).then_some(word)
    }

    /// Takes `character` and the white space after it.
    fn take(&mut self, character: char) -> bool {
        let Some(rest) = self.rest.strip_prefix(character) else {
            return false;
        };
        // What follows a closing brace is the message's own text.
        self.rest = if character == '}' {
            rest
        } else {
            rest.trim_start()
        };
        true
    }
}

fn syntax(at: &str) -> MessageError {
    MessageError::Syntax(at.chars().take(40).collect())
}

/// Lingui marks a count with the text `#`, so a text of only that is a count as well, quoted or not.
fn end_text<'message>(
    parts: &mut Vec<Part<'message>>,
    text: &mut Option<Cow<'message, str>>,
    body: Body,
) {
    if let Some(text) = text.take() {
        parts.push(if body == Body::Plural && text == "#" {
            Part::Count
        } else {
            Part::Text(text)
        });
    }
}

/// Where a quoted text that begins with `'{`, `'}` or `'#` ends, after its last quote.
fn quoted_end(source: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    if !matches!(bytes.get(1), Some(b'{' | b'}' | b'#')) {
        return None;
    }
    let mut index = 2;
    while index < bytes.len() {
        if bytes[index] != b'\'' {
            index += 1;
        } else if bytes.get(index + 1) == Some(&b'\'') {
            index += 2;
        } else {
            return Some(index + 1);
        }
    }
    None
}

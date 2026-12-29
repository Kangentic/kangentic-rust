//! Finds the public items of one Rust file. It reads text and no types, so a name that a macro makes up is not found.

use std::sync::LazyLock;

use regex::Regex;

use crate::patterns::pattern;

/// A longer constant is cut.
const LONGEST_VALUE: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Const,
    Enum,
    Fn,
    Impl,
    Macro,
    Mod,
    Static,
    Struct,
    Trait,
    Type,
    Union,
    Use,
}

#[derive(Debug)]
pub struct Item {
    pub kind: Kind,
    /// For an `impl` the trait.
    pub name: String,
    /// The type or the trait it belongs to.
    pub owner: Option<String>,
    start: usize,
    end: usize,
    body: Option<usize>,
}

pub struct File {
    text: String,
    /// The text with comments and the insides of strings blanked, so that brackets can be counted. Same length.
    code: String,
    is_comment: Vec<bool>,
    pub items: Vec<Item>,
}

const WORD: &str = "[0-9A-Za-z_]";

/// What stands before an item: is it public, and what is it.
static VISIBILITY: LazyLock<Regex> = LazyLock::new(|| pattern(r"^pub(\s*\([^)]*\))?\s+"));
static QUALIFIER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"^(?:default|async|unsafe|extern(?:\s+"[^"]*")?)\s+"#));
static CONST_FN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^const\s+(?:(?:unsafe|async)\s+)*fn(?:[^0-9A-Za-z_]|$)"));
static CONST: LazyLock<Regex> = LazyLock::new(|| pattern(r"^const\s+"));
static MACRO: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[0-9A-Za-z_:]+!\s*[0-9A-Za-z_]*\s*([({\[])"));
static NAME: LazyLock<Regex> = LazyLock::new(|| pattern(&format!("^(?:r#)?{WORD}+")));
static CHARACTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|.)|[^\\'])'"));
static HAS_PUBLIC: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)pub\s"));
static WHERE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)where(?-u:\b)"));
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^&(?:'[0-9A-Za-z_]+ )?(?:mut )?"));
static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^#!?\s*\["));

const KINDS: [(&str, Kind); 12] = [
    ("fn", Kind::Fn),
    ("struct", Kind::Struct),
    ("enum", Kind::Enum),
    ("union", Kind::Union),
    ("trait", Kind::Trait),
    ("type", Kind::Type),
    ("const", Kind::Const),
    ("static", Kind::Static),
    ("mod", Kind::Mod),
    ("use", Kind::Use),
    ("impl", Kind::Impl),
    ("macro_rules!", Kind::Macro),
];

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

struct Header {
    is_public: bool,
    kind: Kind,
    /// Where the name begins.
    length: usize,
}

fn header(code: &str) -> Option<Header> {
    let visibility = VISIBILITY.captures(code);
    let is_public = visibility
        .as_ref()
        .is_some_and(|found| found.get(1).is_none());
    let mut length = visibility.map_or(0, |found| found[0].len());
    loop {
        let rest = &code[length..];
        let is_const_fn = CONST_FN.is_match(rest);
        let found = if is_const_fn {
            CONST.find(rest)
        } else {
            QUALIFIER.find(rest)
        };
        match found {
            Some(found) => length += found.end(),
            None => break,
        }
    }
    let rest = &code[length..];
    let (word, kind) = KINDS.iter().find(|(word, _)| {
        rest.strip_prefix(word)
            .is_some_and(|after| !after.bytes().next().is_some_and(is_word))
    })?;
    let after = &rest[word.len()..];
    length += word.len() + after.len() - after.trim_start().len();
    Some(Header {
        is_public,
        kind: *kind,
        length,
    })
}

/// The bracket that closes the one at `open`.
fn closing(code: &[u8], open: usize) -> usize {
    let mut depth = 0_i32;
    for (index, byte) in code.iter().enumerate().skip(open) {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index;
        }
    }
    code.len() - 1
}

/// Where an item ends, and its body: its `;`, or for one with a body the bracket that closes it.
fn item_end(code: &[u8], from: usize, limit: usize, has_body: bool) -> (usize, Option<usize>) {
    let mut index = from;
    while index < limit {
        match code[index] {
            b';' => return (index + 1, None),
            b'{' if has_body => return (closing(code, index) + 1, Some(index)),
            b'(' | b'[' | b'{' => index = closing(code, index),
            _ => {}
        }
        index += 1;
    }
    (limit, None)
}

/// Where the `<` that a text begins with is closed.
fn angle_end(text: &str) -> usize {
    let (mut depth, mut before) = (0_i32, 0);
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b'<' => depth += 1,
            b'>' if before != b'-' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return index + 1;
        }
        before = byte;
    }
    text.len()
}

fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Goes over a text and blanks what is no code.
struct Blanker<'t> {
    text: &'t [u8],
    code: Vec<u8>,
    is_comment: Vec<bool>,
}

impl Blanker<'_> {
    fn wipe(&mut self, from: usize, to: usize, is_comment: bool) {
        for index in from..to.min(self.text.len()) {
            if self.code[index] != b'\n' {
                self.code[index] = b' ';
            }
            self.is_comment[index] |= is_comment;
        }
    }

    fn find(&self, from: usize, wanted: &[u8]) -> Option<usize> {
        let rest = self.text.get(from..)?;
        rest.windows(wanted.len())
            .position(|part| part == wanted)
            .map(|at| from + at)
    }

    /// Wipes a string whose inside begins at `start`, and gives where its quote is.
    fn plain_string(&mut self, start: usize) -> usize {
        let mut end = start;
        while end < self.text.len() && self.text[end] != b'"' {
            end += if self.text[end] == b'\\' { 2 } else { 1 };
        }
        self.wipe(start, end, false);
        end
    }

    fn block_comment(&self, start: usize) -> usize {
        let (mut depth, mut end) = (1, start + 2);
        while end < self.text.len() && depth > 0 {
            match self.text.get(end..end + 2) {
                Some(b"/*") => (depth, end) = (depth + 1, end + 2),
                Some(b"*/") => (depth, end) = (depth - 1, end + 2),
                _ => end += 1,
            }
        }
        end
    }

    /// The number of `#` of a raw string that begins here, and where its inside begins.
    fn raw_string(&self, index: usize) -> Option<(usize, usize)> {
        let prefix = usize::from(matches!(self.text[index], b'b' | b'c'));
        let rest = self.text[index + prefix..].strip_prefix(b"r")?;
        let hashes = rest.iter().take_while(|byte| **byte == b'#').count();
        (rest.get(hashes) == Some(&b'"')).then_some((hashes, index + prefix + hashes + 2))
    }
}

/// The code of a text, and which of its bytes are a comment.
fn blank(text: &str) -> (String, Vec<bool>) {
    let bytes = text.as_bytes();
    let mut blanker = Blanker {
        text: bytes,
        code: bytes.to_vec(),
        is_comment: vec![false; bytes.len()],
    };
    let mut index = 0;
    while index < bytes.len() {
        let next = bytes.get(index + 1);
        let begins_a_word = index == 0 || !is_word(bytes[index - 1]);
        index = match bytes[index] {
            b'/' if next == Some(&b'/') => {
                let end = blanker.find(index, b"\n").unwrap_or(bytes.len());
                blanker.wipe(index, end, true);
                end
            }
            b'/' if next == Some(&b'*') => {
                let end = blanker.block_comment(index);
                blanker.wipe(index, end, true);
                end
            }
            b'"' => blanker.plain_string(index + 1) + 1,
            b'b' | b'c' if begins_a_word && next == Some(&b'"') => {
                blanker.plain_string(index + 2) + 1
            }
            b'r' | b'b' | b'c' if begins_a_word => match blanker.raw_string(index) {
                Some((hashes, start)) => {
                    let close = [&b"\""[..], &b"#".repeat(hashes)].concat();
                    let end = blanker.find(start, &close).unwrap_or(bytes.len());
                    blanker.wipe(start, end, false);
                    end + 1 + hashes
                }
                None => index + 1,
            },
            // A character, or a lifetime such as 'a, which has no closing quote.
            b'\'' => match CHARACTER.find(&text[index..]) {
                Some(found) => {
                    blanker.wipe(index + 1, index + found.end() - 1, false);
                    index + found.end()
                }
                None => index + 1,
            },
            _ => index + 1,
        };
    }
    (
        String::from_utf8_lossy(&blanker.code).into_owned(),
        blanker.is_comment,
    )
}

impl File {
    pub fn read(text: &str) -> Self {
        let (code, is_comment) = blank(text);
        let mut file = Self {
            text: text.to_owned(),
            code,
            is_comment,
            items: Vec::new(),
        };
        let mut items = Vec::new();
        file.walk(&mut items, 0, file.code.len(), None, false);
        file.items = items;
        file
    }

    fn walk(
        &self,
        items: &mut Vec<Item>,
        from: usize,
        limit: usize,
        owner: Option<&str>,
        everything_is_public: bool,
    ) {
        let code = self.code.as_bytes();
        let mut index = from;
        while index < limit {
            let byte = code[index];
            if byte.is_ascii_whitespace()
                || matches!(byte, b';' | b',')
                || !self.code.is_char_boundary(index)
            {
                index += 1;
                continue;
            }
            if byte == b'#' {
                let Some(open) = self.code[index..].find('[') else {
                    return;
                };
                index = closing(code, index + open) + 1;
                continue;
            }
            let rest = &self.code[index..limit.max(index)];
            if let Some(found) = header(rest) {
                index = self.item(items, index, limit, owner, everything_is_public, &found);
            } else if let Some(found) = MACRO.captures(rest) {
                let open = index + found[0].len() - 1;
                let end = closing(code, open);
                if code[open] == b'{' && HAS_PUBLIC.is_match(&self.code[open..end]) {
                    self.walk(items, open + 1, end, owner, false);
                }
                index = end + 1;
            } else {
                // Not an item this reader knows. Go to the next line, over any bracket.
                let line = rest.split('\n').next().unwrap_or_default();
                index = match line.find(['(', '{', '[']) {
                    Some(open) => closing(code, index + open) + 1,
                    None => index + line.len() + 1,
                };
            }
        }
    }

    /// Takes the item that begins at `start`, and gives where it ends.
    fn item(
        &self,
        items: &mut Vec<Item>,
        start: usize,
        limit: usize,
        owner: Option<&str>,
        everything_is_public: bool,
        found: &Header,
    ) -> usize {
        let kind = found.kind;
        let is_public = everything_is_public || found.is_public;
        let name_at = start + found.length;
        let has_body = !matches!(kind, Kind::Const | Kind::Static | Kind::Type | Kind::Use);
        let (end, body) = item_end(self.code.as_bytes(), name_at, limit, has_body);
        let name = NAME
            .find(&self.code[name_at..])
            .map(|name| name.as_str().to_owned());
        let mut push = |name: String, owner: Option<&str>| {
            items.push(Item {
                kind,
                name,
                owner: owner.map(str::to_owned),
                start,
                end,
                body,
            });
        };
        match kind {
            Kind::Impl => {
                let target = &self.code[name_at..body.unwrap_or(end)];
                let target = &target[..WHERE.find(target).map_or(target.len(), |at| at.start())];
                let target = on_one_line(target);
                let after = if target.starts_with('<') {
                    angle_end(&target)
                } else {
                    0
                };
                let mut parts = split_at_for(target[after..].trim());
                let first = parts.next().unwrap_or_default();
                let second = parts.next();
                let implemented = second.unwrap_or(first);
                let bare = REFERENCE.replace(implemented, "");
                let bare = bare.split(['<', ' ']).next().unwrap_or_default();
                let owner = bare.rsplit("::").next().unwrap_or_default();
                if second.is_some() {
                    push(first.to_owned(), Some(owner));
                } else if let Some(body) = body {
                    self.walk(items, body + 1, end - 1, Some(owner), false);
                }
            }
            Kind::Mod => {
                if let Some(body) = body.filter(|_| is_public && name.is_some()) {
                    self.walk(items, body + 1, end - 1, owner, false);
                }
            }
            Kind::Use => {
                let used = on_one_line(&self.code[name_at..(end - 1).max(name_at)]);
                let is_inside = ["crate::", "self::", "super::"]
                    .iter()
                    .any(|one| used.starts_with(one));
                if is_public && !is_inside && !used.ends_with('*') {
                    push(used, owner);
                }
            }
            Kind::Macro => {}
            _ => {
                if let Some(name) = name.filter(|_| is_public) {
                    push(name.clone(), owner);
                    if let Some(body) = body.filter(|_| kind == Kind::Trait) {
                        self.walk(items, body + 1, end - 1, Some(&name), true);
                    }
                }
            }
        }
        end
    }

    pub fn line_of(&self, item: &Item) -> usize {
        self.text[..item.start].matches('\n').count() + 1
    }

    /// One item's text, with no comments, attributes or empty lines, and no body for a function or a trait.
    pub fn definition(&self, item: &Item) -> String {
        let stops_at_body = matches!(item.kind, Kind::Fn | Kind::Trait);
        let end = item.body.filter(|_| stops_at_body).unwrap_or(item.end);
        let code = self.code.as_bytes();
        let (mut shown, mut index) = (Vec::new(), item.start);
        while index < end {
            if code[index] == b'#' && ATTRIBUTE.is_match(&self.code[index..]) {
                let open = self.code[index..].find('[').unwrap_or_default();
                index = closing(code, index + open);
            } else if !self.is_comment[index] {
                shown.push(self.text.as_bytes()[index]);
            }
            index += 1;
        }
        let shown = String::from_utf8_lossy(&shown);
        let mut lines: Vec<&str> = shown
            .split('\n')
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .collect();
        if lines.last().is_some_and(|line| line.trim() == "}") {
            let indent = |line: &&str| line.len() - line.trim_start_matches(' ').len();
            let indent = lines.iter().skip(1).map(indent).min().unwrap_or_default();
            for line in lines.iter_mut().skip(1) {
                *line = &line[indent..];
            }
        }
        let joined = lines.join("\n");
        let is_value = matches!(item.kind, Kind::Const | Kind::Static);
        match joined.char_indices().nth(LONGEST_VALUE) {
            Some((cut, _)) if is_value => {
                format!(
                    "{}\n... ({} characters)",
                    &joined[..cut],
                    joined.chars().count()
                )
            }
            _ => joined,
        }
    }
}

/// `Trait for Type`, split at each ` for ` that does not begin a `for<'a>`.
fn split_at_for(target: &str) -> impl Iterator<Item = &str> {
    let mut rest = Some(target);
    std::iter::from_fn(move || {
        let text = rest?;
        let mut places = text.match_indices(" for ").map(|(at, _)| at);
        let place = places.find(|at| !text[at + 5..].starts_with('<'));
        rest = place.map(|at| &text[at + 5..]);
        Some(place.map_or(text, |at| &text[..at]))
    })
}

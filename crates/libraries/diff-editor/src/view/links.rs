//! The links in a text. A port of `linkComputer.js`, of `getLinks.js`, and for HTML of `htmlLinks.js` and `htmlScanner.js`
//! of `vscode-html-languageservice`.

use super::characters::is_space;
use super::copied::System;
use super::text::Text;
use super::told::{Message, Word};
use crate::ranges::{Position, Range};

/// A link, and where it is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Within one line.
    pub range: Range,
    pub url: String,
}

/// What a click on a link does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    /// To the browser.
    Outside,
    /// To a place in the same text.
    To(Position),
    /// Nowhere, because the original knows no other file.
    Nowhere,
}

/// Where a link leads from the text with this address: `openerService.js`.
#[must_use]
pub fn leads(url: &str, address: &str) -> Leads {
    let starts = |scheme: &str| {
        let start = url.get(..scheme.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    if starts("http:") || starts("https:") {
        return Leads::Outside;
    }
    let place = url.strip_prefix(address);
    let place = place.and_then(|place| place.strip_prefix('#')?.split_once(','));
    let place = place.and_then(|(line, column)| Some((line.parse().ok()?, column.parse().ok()?)));
    place.map_or(Leads::Nowhere, |(line, column)| {
        Leads::To(Position::new(line, column))
    })
}

impl Link {
    /// What is told of it: `getHoverMessage` of `links.js`, as `markdownRenderer.js` draws it.
    #[must_use]
    pub fn message(&self, system: System) -> Message {
        let text = "Follow link";
        let keys = if system == System::Mac {
            " (cmd + click)"
        } else {
            " (ctrl + click)"
        };
        let url = unescaped(&self.url).replace(' ', "%20");
        let scheme = url
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase());
        let link = match scheme.as_deref() {
            Some("http" | "https") => {
                Some((url.clone(), if is_placeholder(&url) { "" } else { &url }))
            }
            Some("file") if url.starts_with("file:") => {
                Some((file_path(&url, system == System::Windows), ""))
            }
            Some("file") => Some((url.clone(), "")),
            // The original draws no link of another kind.
            _ => None,
        };
        let words = match link {
            Some((title, href)) => vec![
                Word::Link {
                    text,
                    title,
                    href: href.to_owned(),
                    url,
                },
                Word::Plain(keys.to_owned()),
            ],
            None => vec![Word::Plain(format!("{text}{keys}"))],
        };
        Message {
            range: self.range,
            words,
            copied: None,
            is_wider: false,
        }
    }
}

/// Without the backslashes that Markdown takes for its own.
fn unescaped(url: &str) -> String {
    let mut text = String::with_capacity(url.len());
    let mut letters = url.chars().peekable();
    while let Some(letter) = letters.next() {
        let escapes = |next: &char| "\\`*_{}[]()#+-.!~".contains(*next);
        let next = (letter == '\\').then(|| letters.next_if(escapes)).flatten();
        text.push(next.unwrap_or(letter));
    }
    text
}

/// `^https?://_[^/?#]*_(?:[/?#]|$)`
fn is_placeholder(url: &str) -> bool {
    let host = url
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(rest));
    host.is_some_and(|host| host.len() > 1 && host.starts_with('_') && host.ends_with('_'))
}

/// `URI.fsPath`, and the place in the file after it.
fn file_path(url: &str, is_windows: bool) -> String {
    let (rest, place) = url
        .split_once('#')
        .map_or((url, None), |(rest, place)| (rest, Some(place)));
    let rest = rest.split('?').next().unwrap_or(rest);
    let rest = rest.get("file:".len()..).unwrap_or_default();
    let (host, path) = rest.strip_prefix("//").map_or(("", rest), |rest| {
        rest.split_at(rest.find('/').unwrap_or(rest.len()))
    });
    let path = if path.is_empty() {
        "/".to_owned()
    } else {
        decoded(path)
    };
    let bytes = path.as_bytes();
    let has_drive = bytes.first() == Some(&b'/')
        && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(2) == Some(&b':');
    let path = if !host.is_empty() && path.len() > 1 {
        format!("//{}{path}", decoded(host))
    } else if has_drive {
        format!(
            "{}{}",
            char::from(bytes[1]).to_ascii_lowercase(),
            &path[2..]
        )
    } else {
        path
    };
    let place = place.map(|place| format!("#{}", decoded(place)));
    let path = if is_windows {
        path.replace('/', "\\")
    } else {
        path
    };
    format!("{path}{}", place.unwrap_or_default())
}

/// All links of a text, in its order, and none of one that is too long. `address` is what the original calls the text.
#[must_use]
pub fn links(text: &Text, language: &str, address: &str) -> Vec<Link> {
    if text.is_past_links() {
        return Vec::new();
    }
    let lines = text.lines().iter().enumerate();
    let found = lines.flat_map(|(index, line)| in_line(line.as_ref(), index + 1));
    let found = found.collect();
    if matches!(language, "html" | "handlebars" | "razor") {
        joined(found, in_attributes(text, language, address))
    } else {
        found
    }
}

/// `LinksList._union`. Where two are at one place, the later one stays.
fn joined(old: Vec<Link>, new: Vec<Link>) -> Vec<Link> {
    let mut all = Vec::with_capacity(old.len() + new.len());
    let mut old = old.into_iter().peekable();
    for link in new {
        let start = (link.range.start.line, link.range.start.column);
        while let Some(other) = old.next_if(|other| {
            let (place, line) = (other.range, link.range.start.line);
            let touches = place.start.line == line
                && place.start.column <= link.range.end.column
                && link.range.start.column <= place.end.column;
            touches || (place.start.line, place.start.column) < start
        }) {
            let touches = other.range.start.line == link.range.start.line
                && link.range.start.column <= other.range.end.column;
            if !touches {
                all.push(other);
            }
        }
        all.push(link);
    }
    all.extend(old);
    all
}

const fn unit(letter: char) -> u16 {
    letter as u16
}

// Any text

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Usual,
    Ends,
    /// It can be inside, and not at the end.
    NotLast,
}

fn class_of(unit: u16) -> Class {
    const ENDS: &str = " \t<>'\"、。｡､，．：；‘〈「『〔（［｛｢｣｝］）〕』」〉’｀～…|";
    match char::from_u32(u32::from(unit)) {
        Some('.' | ',' | ';' | ':') => Class::NotLast,
        Some(letter) if ENDS.contains(letter) => Class::Ends,
        _ => Class::Usual,
    }
}

/// How far a link has been read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Read {
    /// This much of `http`, or that and an `s`.
    Http(usize),
    File(usize),
    /// All of the name, and this much of `://`.
    Named(usize),
    /// The whole start.
    Started,
    Inside,
}

impl Read {
    const NONE: Self = Self::Http(0);

    fn next(self, unit: u16) -> Option<Self> {
        let letter = u8::try_from(unit).ok()?.to_ascii_lowercase();
        match self {
            Self::Http(0) if letter == b'f' => Some(Self::File(1)),
            Self::Http(4) if letter == b's' => Some(Self::Named(0)),
            Self::Http(4) if letter == b':' => Some(Self::Named(1)),
            Self::Http(count) => {
                (b"http".get(count) == Some(&letter)).then_some(Self::Http(count + 1))
            }
            Self::File(count) if b"file".get(count) == Some(&letter) => Some(if count == 3 {
                Self::Named(0)
            } else {
                Self::File(count + 1)
            }),
            Self::Named(count) if b"://".get(count) == Some(&letter) => Some(if count == 2 {
                Self::Started
            } else {
                Self::Named(count + 1)
            }),
            _ => None,
        }
    }
}

/// `LinkComputer.computeLinks`, for one line.
fn in_line(line: &[u16], number: usize) -> Vec<Link> {
    let mut found = Vec::new();
    // Most lines have none.
    if !line.contains(&unit(':')) {
        return found;
    }
    let (mut read, mut start, mut before) = (Read::NONE, 0, 0);
    let (mut round, mut square, mut curly, mut in_square) = (false, false, false, false);
    for (at, &unit) in line.iter().enumerate() {
        let letter = char::from_u32(u32::from(unit)).unwrap_or('\0');
        let is_quote = |unit: u16| [b'\'', b'"', b'`'].map(u16::from).contains(&unit);
        let ends = |ends: bool| if ends { Class::Ends } else { Class::Usual };
        let goes_on = match read {
            Read::Inside => {
                let class = match letter {
                    '(' => {
                        round = true;
                        Class::Usual
                    }
                    ')' => ends(!round),
                    '[' => {
                        (square, in_square) = (true, true);
                        Class::Usual
                    }
                    ']' => {
                        in_square = false;
                        ends(!square)
                    }
                    '{' => {
                        curly = true;
                        Class::Usual
                    }
                    '}' => ends(!curly),
                    '\'' | '"' | '`' => ends(before == unit || !is_quote(before)),
                    '*' => ends(before == unit),
                    ' ' => ends(!in_square),
                    _ => class_of(unit),
                };
                if class == Class::Ends {
                    found.push(link_in_line(line, number, start, at));
                }
                class != Class::Ends
            }
            Read::Started => {
                square |= letter == '[';
                read = Read::Inside;
                letter == '[' || class_of(unit) != Class::Ends
            }
            _ => {
                let next = read.next(unit);
                read = next.unwrap_or(read);
                next.is_some()
            }
        };
        if !goes_on {
            read = Read::NONE;
            // The original does not forget that it was in square brackets.
            (round, square, curly) = (false, false, false);
            (start, before) = (at + 1, unit);
        }
    }
    if read == Read::Inside {
        found.push(link_in_line(line, number, start, line.len()));
    }
    found
}

/// `LinkComputer._createLink`
fn link_in_line(line: &[u16], number: usize, start: usize, end: usize) -> Link {
    let mut last = end - 1;
    while last > start && class_of(line[last]) == Class::NotLast {
        last -= 1;
    }
    let before = start.checked_sub(1).map(|before| line[before]);
    let pairs = [('(', ')'), ('[', ']'), ('{', '}')];
    if pairs
        .iter()
        .any(|(open, close)| before == Some(unit(*open)) && line[last] == unit(*close))
    {
        last -= 1;
    }
    let place = |index| Position::new(number, index + 1);
    Link {
        range: Range::new(place(start), place(last + 1)),
        url: String::from_utf16_lossy(&line[start..=last]),
    }
}

// HTML

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token {
    StartTag,
    AttributeName,
    AttributeValue,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Within {
    Content,
    Comment,
    Doctype,
    EndTagOpened,
    EndTag,
    StartTagOpened,
    Tag,
    AttributeNamed,
    AttributeValue,
    Script,
    Style,
}

/// `createScanner`
struct Scanner<'text> {
    source: &'text [u16],
    at: usize,
    within: Within,
    has_space: bool,
    tag: String,
    attribute: String,
    /// The value of `type`.
    kind: String,
}

fn is_blank(unit: u16) -> bool {
    [b' ', b'\t', b'\n', 0x0C, b'\r']
        .map(u16::from)
        .contains(&unit)
}

fn is_word(unit: u16) -> bool {
    u8::try_from(unit).is_ok_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u16> {
        self.source.get(self.at).copied()
    }

    fn takes(&mut self, text: &str) -> bool {
        let is_there = self.is_there(self.at, text);
        if is_there {
            self.at += text.len();
        }
        is_there
    }

    /// Whether this ASCII text is at a place, in any case.
    fn is_there(&self, at: usize, text: &str) -> bool {
        self.source.get(at..at + text.len()).is_some_and(|there| {
            let mut pairs = there.iter().zip(text.bytes());
            pairs.all(|(unit, byte)| {
                u8::try_from(*unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&byte))
            })
        })
    }

    fn take_while(&mut self, belongs: impl Fn(u16) -> bool) -> usize {
        let start = self.at;
        while self.peek().is_some_and(&belongs) {
            self.at += 1;
        }
        start
    }

    fn skip_to(&mut self, text: &str) -> bool {
        while self.at < self.source.len() {
            if self.is_there(self.at, text) {
                return true;
            }
            self.at += 1;
        }
        false
    }

    fn text(&self, start: usize) -> String {
        String::from_utf16_lossy(&self.source[start..self.at])
    }

    fn skip_blanks(&mut self) -> bool {
        self.take_while(is_blank) < self.at
    }

    /// The next piece, with its start. It ends where the scanner stands.
    fn next(&mut self) -> Option<(Token, usize)> {
        let start = self.at;
        if start >= self.source.len() {
            return None;
        }
        // Some states say nothing, take nothing, and leave it to the next one. One that says something took something.
        loop {
            if let Some(token) = self.step(start) {
                return Some((token, start));
            }
        }
    }

    fn step(&mut self, start: usize) -> Option<Token> {
        match self.within {
            Within::Comment => {
                if self.takes("-->") {
                    self.within = Within::Content;
                } else {
                    self.skip_to("-->");
                }
            }
            Within::Doctype => {
                if self.takes(">") {
                    self.within = Within::Content;
                } else {
                    self.skip_to(">");
                }
            }
            Within::Content => {
                if !self.takes("<") {
                    self.skip_to("<");
                } else if self.takes("!--") {
                    self.within = Within::Comment;
                } else if self.takes("!doctype") {
                    self.within = Within::Doctype;
                } else if self.takes("/") {
                    self.within = Within::EndTagOpened;
                } else {
                    self.within = Within::StartTagOpened;
                }
            }
            Within::EndTagOpened => {
                if !self.element_name().is_empty() {
                    self.within = Within::EndTag;
                } else if !self.skip_blanks() {
                    self.within = Within::EndTag;
                    self.skip_to(">");
                    return (self.at > start).then_some(Token::Other);
                }
            }
            Within::EndTag => {
                if !self.skip_blanks() {
                    self.at += 1;
                    self.within = Within::Content;
                }
            }
            Within::StartTagOpened => {
                self.tag = self.element_name();
                self.kind.clear();
                self.attribute.clear();
                if !self.tag.is_empty() {
                    self.has_space = false;
                    self.within = Within::Tag;
                    return Some(Token::StartTag);
                }
                if !self.skip_blanks() {
                    self.within = Within::Tag;
                    self.skip_to(">");
                    return (self.at > start).then_some(Token::Other);
                }
            }
            Within::Tag => return Some(self.step_in_tag()),
            Within::AttributeNamed => {
                if self.skip_blanks() {
                    self.has_space = true;
                } else if self.takes("=") {
                    self.within = Within::AttributeValue;
                } else {
                    self.within = Within::Tag;
                    return None;
                }
            }
            Within::AttributeValue => {
                if !self.skip_blanks() {
                    let is_value = self.attribute_value();
                    self.within = Within::Tag;
                    self.has_space = false;
                    return is_value.then_some(Token::AttributeValue);
                }
            }
            Within::Script => {
                self.skip_script();
                self.within = Within::Content;
                return (self.at > start).then_some(Token::Other);
            }
            Within::Style => {
                self.skip_to("</style");
                self.within = Within::Content;
                return (self.at > start).then_some(Token::Other);
            }
        }
        Some(Token::Other)
    }

    fn element_name(&mut self) -> String {
        let is_first = |unit: u16| is_word(unit) || unit == u16::from(b':');
        if !self.peek().is_some_and(is_first) {
            return String::new();
        }
        let start =
            self.take_while(|unit| is_first(unit) || [b'-', b'.'].map(u16::from).contains(&unit));
        self.text(start).to_ascii_lowercase()
    }

    fn step_in_tag(&mut self) -> Token {
        if self.skip_blanks() {
            self.has_space = true;
            return Token::Other;
        }
        if self.has_space {
            let ends = |unit: u16| {
                is_space(unit)
                    || matches!(unit, 0..=0x0F | 0x7F..=0x9F)
                    || u8::try_from(unit).is_ok_and(|byte| b"\"'></=".contains(&byte))
            };
            let start = self.take_while(|unit| !ends(unit));
            self.attribute = self.text(start).to_lowercase();
            if !self.attribute.is_empty() {
                self.within = Within::AttributeNamed;
                self.has_space = false;
                return Token::AttributeName;
            }
        }
        if self.takes("/>") {
            self.within = Within::Content;
        } else if self.takes(">") {
            let is_markup =
                ["text/x-handlebars-template", "text/html"].contains(&self.kind.as_str());
            self.within = match self.tag.as_str() {
                "script" if !is_markup => Within::Script,
                "style" => Within::Style,
                _ => Within::Content,
            };
        } else {
            self.at += 1;
        }
        Token::Other
    }

    fn attribute_value(&mut self) -> bool {
        let ends = |unit: u16| {
            is_space(unit) || u8::try_from(unit).is_ok_and(|byte| b"\"'`=<>".contains(&byte))
        };
        let start = self.take_while(|unit| !ends(unit));
        let is_named_type = self.attribute == "type";
        if self.at > start {
            // As in `<a href=http://a/>`.
            if self.is_there(self.at - 1, "/>") {
                self.at -= 1;
            }
            if is_named_type {
                self.kind = self.text(start);
            }
            if self.at > start {
                return true;
            }
        }
        let quote = if self.takes("'") {
            "'"
        } else if self.takes("\"") {
            "\""
        } else {
            return false;
        };
        if self.skip_to(quote) {
            self.at += 1;
        }
        if is_named_type {
            let inside = self.source.get(start + 1..self.at - 1).unwrap_or_default();
            self.kind = String::from_utf16_lossy(inside);
        }
        true
    }

    /// Goes to the end of a script, past what looks like one in a comment.
    fn skip_script(&mut self) {
        let mut depth = 1;
        while self.at < self.source.len() {
            let start = self.at;
            if self.takes("<!--") {
                depth = if depth == 1 { 2 } else { depth };
            } else if self.takes("-->") {
                depth = 1;
            } else if self.takes("<script") {
                self.end_script_tag();
                depth = if depth == 2 { 3 } else { depth };
            } else if self.takes("</script") {
                self.end_script_tag();
                if depth != 3 {
                    self.at = start;
                    return;
                }
                depth = 2;
            } else {
                self.at += 1;
            }
        }
    }

    fn end_script_tag(&mut self) {
        self.take_while(is_space);
        self.takes("/");
        self.takes(">");
    }
}

/// `HTMLDataManager.isPathAttribute`
fn is_path(tag: &str, attribute: &str) -> bool {
    match attribute {
        "src" | "href" => true,
        "background" => tag == "body",
        "cite" => matches!(tag, "blockquote" | "del" | "ins" | "q"),
        "action" => tag == "form",
        "longdesc" => matches!(tag, "frame" | "img"),
        "data" => tag == "object",
        "formaction" => matches!(tag, "button" | "input"),
        "icon" => tag == "command",
        "manifest" => tag == "html",
        "poster" => tag == "video",
        _ => false,
    }
}

/// Without the quotes around it, and whether it had some.
fn unquoted(value: &str) -> (&str, bool) {
    for quote in ['\'', '"'] {
        if value.len() == 1 && value.starts_with(quote) {
            return ("", true);
        }
        if let Some(inside) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return (inside, true);
        }
    }
    (value, false)
}

/// `HTMLDocumentLinks.findDocumentLinks`
fn in_attributes(text: &Text, language: &str, address: &str) -> Vec<Link> {
    let mut source = Vec::new();
    let mut starts = Vec::with_capacity(text.count());
    for line in text.lines() {
        if !starts.is_empty() {
            source.push(unit('\n'));
        }
        starts.push(source.len());
        source.extend_from_slice(line.as_ref());
    }
    let place = |at: usize| {
        let line = starts.partition_point(|start| *start <= at);
        Position::new(line, at - starts[line - 1] + 1)
    };
    let mut scanner = Scanner {
        source: &source,
        at: 0,
        within: Within::Content,
        has_space: false,
        tag: String::new(),
        attribute: String::new(),
        kind: String::new(),
    };
    let (mut tag, mut attribute) = (String::new(), None);
    let (mut after_base, mut base) = (false, None::<String>);
    let (mut found, mut names) = (Vec::new(), Vec::new());
    while let Some((token, start)) = scanner.next() {
        let end = scanner.at;
        match token {
            Token::StartTag => {
                tag.clone_from(&scanner.tag);
                if base.as_ref().is_none_or(String::is_empty) {
                    after_base = tag == "base";
                }
            }
            Token::AttributeName => attribute = Some(scanner.attribute.clone()),
            Token::AttributeValue => {
                let value = scanner.text(start);
                let (inside, has_quotes) = unquoted(&value);
                if attribute.as_ref().is_some_and(|name| is_path(&tag, name)) {
                    if after_base {
                        base.get_or_insert_with(|| inside.to_owned());
                    } else if let Some(url) = address_of(inside, language, address) {
                        let edge = usize::from(has_quotes);
                        let range = Range::new(place(start + edge), place(end - edge));
                        found.push(Link { range, url });
                    }
                    after_base = false;
                    attribute = None;
                } else if attribute.as_deref() == Some("id") {
                    names.push((inside.to_owned(), start));
                }
            }
            Token::Other => {}
        }
    }
    for link in &mut found {
        let name = link.url.strip_prefix(address);
        let Some(name) = name.and_then(|name| name.strip_prefix('#')) else {
            continue;
        };
        let named = names.iter().rev().find(|(own, _)| own == name);
        link.url = named.map_or_else(
            || address.to_owned(),
            |(_, at)| {
                let place = place(*at);
                format!("{address}#{},{}", place.line, place.column)
            },
        );
    }
    found
}

/// `validateRef`, `getWorkspaceUrl` and `validateAndCleanURI`
fn address_of(written: &str, language: &str, address: &str) -> Option<String> {
    let is_template =
        language == "handlebars" && (written.contains("{{") || written.contains("}}"));
    let has_word = written.encode_utf16().any(is_word);
    let written_from = written.trim_start_matches(|letter: char| {
        let mut units = [0; 2];
        letter
            .encode_utf16(&mut units)
            .iter()
            .all(|unit| is_space(*unit))
    });
    if is_template || !has_word || written.contains(['\n', '\r']) {
        return None;
    }
    let scheme = written_from.split_once(':').filter(|(scheme, _)| {
        let belongs = |byte: u8| is_word(u16::from(byte)) || b"+.-".contains(&byte);
        !scheme.starts_with(['+', '.', '-']) && !scheme.is_empty() && scheme.bytes().all(belongs)
    });
    if let Some((scheme, _)) = scheme {
        let scheme = scheme.to_ascii_lowercase();
        return match scheme.as_str() {
            "http" | "https" => Some(written_from.to_owned()),
            "file" => Some(cleaned(written_from)),
            _ => None,
        };
    }
    if written_from.starts_with('#') {
        return Some(format!("{address}{written_from}"));
    }
    if written_from.starts_with("//") {
        return Some(format!("http:{written_from}"));
    }
    Some(cleaned(written_from))
}

/// The address of a file without its question and its place. One with neither stays as it is written.
fn cleaned(written: &str) -> String {
    let Some(end) = written.find(['?', '#']) else {
        return written.to_owned();
    };
    let has_nothing_after = |mark: char| match written.split_once(mark) {
        Some((_, rest)) if mark == '?' => rest.split('#').next().is_none_or(str::is_empty),
        Some((_, rest)) => rest.is_empty(),
        None => true,
    };
    let asks = written[..end].len() < written.len() && written[end..].starts_with('?');
    let has_question = asks && !has_nothing_after('?');
    if !has_question && has_nothing_after('#') {
        return written.to_owned();
    }
    let path = &written[..end];
    let path = path.split_once(':').map_or(path, |(_, path)| path);
    let (host, path) = path.strip_prefix("//").map_or(("", path), |rest| {
        rest.split_at(rest.find('/').unwrap_or(rest.len()))
    });
    let path = decoded(path);
    let slash = if path.starts_with('/') { "" } else { "/" };
    let mut path = format!("{slash}{path}");
    let bytes = path.as_bytes();
    if bytes.get(2) == Some(&b':') && bytes[1].is_ascii_uppercase() {
        path = format!("/{}{}", bytes[1].to_ascii_lowercase() as char, &path[2..]);
    }
    let path = path.replace('#', "%23").replace('?', "%3F");
    format!("file://{}{path}", decoded(host).to_lowercase())
}

/// `percentDecode`: only a run that is text as a whole is read.
fn decoded(written: &str) -> String {
    let bytes = written.as_bytes();
    let mut text = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = |at: usize| {
            let digits = bytes.get(at..at + 3).filter(|run| run[0] == b'%')?;
            u8::from_str_radix(std::str::from_utf8(&digits[1..]).ok()?, 16).ok()
        };
        let run: Vec<u8> = (at..).step_by(3).map_while(code).collect();
        if run.is_empty() {
            text.push(bytes[at]);
            at += 1;
        } else {
            let end = at + run.len() * 3;
            let is_text = std::str::from_utf8(&run).is_ok();
            text.extend_from_slice(if is_text { &run } else { &bytes[at..end] });
            at = end;
        }
    }
    String::from_utf8_lossy(&text).into_owned()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// What moves the scanner from one state to another, and what stands around it.
    const PIECES: [&str; 34] = [
        "<",
        ">",
        "/",
        "=",
        "'",
        "\"",
        "`",
        " ",
        "\n",
        "\t",
        "-",
        ":",
        ".",
        "&",
        "a",
        "É",
        "😀",
        "</",
        "/>",
        "<!--",
        "-->",
        "<!doctype",
        "<a href=",
        "<base href=",
        "<p id=",
        "<script",
        "</script",
        "<script type='text/html'>",
        "<style>",
        "</style",
        "http://a.b/",
        "#a",
        "{{",
        "file:c?",
    ];

    fn any_markup() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            8 => prop::sample::select(&PIECES[..]).prop_map(str::to_owned),
            1 => any::<char>().prop_map(String::from),
        ];
        prop::collection::vec(piece, 0..50).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        /// Nothing looks for a scanner that stands still, so it must never do.
        #[test]
        fn the_scanner_takes_something_within_two_steps(
            markup in any_markup(),
            others in prop::collection::vec((any::<prop::sample::Index>(), any::<u16>()), 0..4),
        ) {
            let mut source: Vec<u16> = markup.encode_utf16().collect();
            for (place, unit) in others {
                source.insert(place.index(source.len() + 1), unit);
            }
            let mut scanner = Scanner {
                source: &source,
                at: 0,
                within: Within::Content,
                has_space: false,
                tag: String::new(),
                attribute: String::new(),
                kind: String::new(),
            };
            while scanner.at < source.len() {
                let start = scanner.at;
                let told = scanner.step(start).or_else(|| scanner.step(start));
                prop_assert!(told.is_some(), "nothing was told at {start}");
                prop_assert!(scanner.at > start, "it stands still at {start}");
                prop_assert!(scanner.at <= source.len(), "it went past the end from {start}");
            }
            prop_assert!(scanner.next().is_none());
        }

        #[test]
        fn links_are_in_order_and_in_their_lines(
            markup in any_markup(),
            language in prop::sample::select(vec!["html", "handlebars", "razor", "plaintext"]),
        ) {
            let text = Text::new(&markup);
            let mut before = Position::new(1, 1);
            for Link { range: Range { start, end }, .. } in links(&text, language, "inmemory://model/1") {
                prop_assert!(before <= start && start < end, "{before:?} {start:?} {end:?}");
                prop_assert!(start.line == end.line && end.column <= text.last_column(end.line));
                before = start;
            }
        }
    }
}

//! The colors a text names, for the small squares before them. A port of `defaultDocumentColorsComputer.js`, and for the
//! style languages of what `vscode-css-languageservice` finds.
//!
//! The service reads a whole syntax tree. This reads the same places from the words: the value of a declaration, and
//! what a call of a mixin or a function gets. After a mistake in a file the service can skip more than this does.

use std::sync::LazyLock;

use regex::Regex;

use crate::ranges::Position;
use crate::view::text::Text;

/// `colorDecoratorsLimit`
const MOST: usize = 500;

/// A color, and where it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    pub place: Position,
    /// As a style reads it.
    pub color: String,
}

/// Red, green, blue and how much of it shows, each up to 1.
type Color = [f64; 4];

/// The first colors of a text, in its order.
#[must_use]
pub fn swatches(text: &Text, language: &str) -> Vec<Swatch> {
    if text.is_huge() {
        return Vec::new();
    }
    match language {
        "css" | "scss" | "less" => in_styles(text, language != "css"),
        // Its colors come from a schema, and no file has one.
        "json" => Vec::new(),
        _ => (FORMS.as_ref()).map_or_else(Vec::new, |forms| in_any_text(text, forms)),
    }
}

fn swatch(place: Position, [red, green, blue, alpha]: Color) -> Swatch {
    let byte = |part: f64| (part * 255.0 + 0.5).floor().clamp(0.0, 255.0);
    let alpha = (alpha.clamp(0.0, 1.0) * 1000.0 + 0.5).floor() / 1000.0;
    let color = format!(
        "rgba({}, {}, {}, {alpha})",
        byte(red),
        byte(green),
        byte(blue)
    );
    Swatch { place, color }
}

/// The color of the digits after a `#`: `parseHex`.
fn from_digits(digits: &[u8]) -> Option<Color> {
    let digit = |index: usize| {
        let digit = char::from(*digits.get(index)?).to_digit(16)?;
        Some(f64::from(digit))
    };
    let part = |index: usize| match digits.len() {
        3 | 4 => Some(digit(index)? * 17.0 / 255.0),
        _ => Some((digit(index * 2)? * 16.0 + digit(index * 2 + 1)?) / 255.0),
    };
    let alpha = match digits.len() {
        3 | 6 => 1.0,
        4 | 8 => part(3)?,
        _ => return None,
    };
    Some([part(0)?, part(1)?, part(2)?, alpha])
}

// Any language

const BYTE: &str = r"(25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9][0-9]|[0-9])";
const HUE: &str =
    r"((?:360(?:\.0+)?|(?:36[0]|3[0-5][0-9]|[12][0-9][0-9]|[1-9]?[0-9])(?:\.[0-9]+)?))";
const PERCENT: &str = r"(100(?:\.0+)?|[0-9]{1,2}[.][0-9]*|[0-9]{1,2})%";
const NEXT: &str = r"\s*[\s,]\s*";
const LAST: &str = r"\s*(?:[\s,]|[\s]*/)\s*";

struct Forms {
    start: Regex,
    rgb: Regex,
    rgba: Regex,
    hsl: Regex,
    hsla: Regex,
}

/// The forms monaco knows, or none when one of them could not be read.
static FORMS: LazyLock<Option<Forms>> = LazyLock::new(|| {
    let bytes = format!(r"^\(\s*{BYTE}{NEXT}{BYTE}{NEXT}{BYTE}");
    let angles = format!(r"^\(\s*{HUE}{NEXT}{PERCENT}{NEXT}{PERCENT}");
    let alpha = format!(r"{LAST}(0[.][0-9]+|[.][0-9]+|[01][.]|[01])");
    let long_alpha = format!(r"{LAST}(0[.][0-9]+|[.][0-9]+|[01][.]0*|[01])");
    let end = r"\s*\)$";
    Some(Forms {
        // A letter that is not ASCII ends no word in the original.
        start: Regex::new(r"(?-u:\b)(rgb|rgba|hsl|hsla)(\([0-9\s,.%/]*\))|#[A-Fa-f0-9]+").ok()?,
        rgb: Regex::new(&format!("{bytes}{end}")).ok()?,
        rgba: Regex::new(&format!("{bytes}{alpha}{end}")).ok()?,
        hsl: Regex::new(&format!("{angles}{end}")).ok()?,
        hsla: Regex::new(&format!("{angles}{long_alpha}{end}")).ok()?,
    })
});

fn in_any_text(text: &Text, forms: &Forms) -> Vec<Swatch> {
    let mut found = Vec::new();
    for (index, units) in text.lines().iter().enumerate() {
        // Most lines have none, and need not become text for that.
        if !units
            .iter()
            .any(|unit| [u16::from(b'#'), u16::from(b'(')].contains(unit))
        {
            continue;
        }
        let line = String::from_utf16_lossy(units);
        let (mut read, mut column) = (0, 1);
        let found_here = forms.start.captures_iter(&line);
        for (whole, captures) in found_here.filter_map(|found| Some((found.get(0)?, found))) {
            let color = match (captures.get(1), captures.get(2)) {
                (Some(name), Some(values)) => from_call(forms, name.as_str(), values.as_str()),
                _ => stands_alone(&line, whole.range())
                    .then(|| from_digits(&whole.as_str().as_bytes()[1..]))
                    .flatten(),
            };
            if let Some(color) = color {
                column += line[read..whole.start()].encode_utf16().count();
                read = whole.start();
                found.push(swatch(Position::new(index + 1, column), color));
                if found.len() == MOST {
                    return found;
                }
            }
        }
    }
    found
}

/// Whether digits are written as a color is: after a quote or a blank, and before one of those or the end of a value.
fn stands_alone(line: &str, range: std::ops::Range<usize>) -> bool {
    let before = line[..range.start].chars().next_back();
    let after = line[range.end..].chars().next();
    before.is_none_or(|before| before.is_whitespace() || "'\"".contains(before))
        && after.is_none_or(|after| after.is_whitespace() || "'\";,)".contains(after))
}

fn from_call(forms: &Forms, name: &str, values: &str) -> Option<Color> {
    let form = match name {
        "rgb" => &forms.rgb,
        "rgba" => &forms.rgba,
        "hsl" => &forms.hsl,
        _ => &forms.hsla,
    };
    let captures = form.captures(values)?;
    let numbers = captures.iter().skip(1).flatten();
    let numbers: Vec<f64> = numbers
        .filter_map(|number| number.as_str().parse().ok())
        .collect();
    let (&[first, second, third], rest) = numbers.split_first_chunk::<3>()?;
    let alpha = rest.first().copied().unwrap_or(1.0);
    if name.starts_with("rgb") {
        return Some([first / 255.0, second / 255.0, third / 255.0, alpha]);
    }
    let thousandth = |part: f64| (part.min(1.0) * 1000.0 + 0.5).floor() / 1000.0;
    Some(from_angle(
        first.trunc() / 360.0,
        thousandth(second / 100.0),
        thousandth(third / 100.0),
        alpha,
    ))
}

/// `HSLA.toRGBA`. The hue goes up to 1.
fn from_angle(hue: f64, saturation: f64, lightness: f64, alpha: f64) -> Color {
    let high = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let low = 2.0 * lightness - high;
    let part = |turn: f64| {
        let turn = if turn < 0.0 { turn + 1.0 } else { turn };
        let turn = if turn > 1.0 { turn - 1.0 } else { turn };
        if turn < 1.0 / 6.0 {
            low + (high - low) * 6.0 * turn
        } else if turn < 0.5 {
            high
        } else if turn < 2.0 / 3.0 {
            low + (high - low) * (2.0 / 3.0 - turn) * 6.0
        } else {
            low
        }
    };
    if saturation == 0.0 {
        return [lightness, lightness, lightness, alpha];
    }
    let third = 1.0 / 3.0;
    [part(hue + third), part(hue), part(hue - third), alpha]
}

// The style languages

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A name, also one that starts with `$` or `@`.
    Word,
    /// `#` and what follows it.
    Hash,
    /// With its unit.
    Number,
    Text,
    Sign(u8),
}

#[derive(Clone, Debug)]
struct Token<'text> {
    kind: Kind,
    text: &'text str,
    start: usize,
}

impl Token<'_> {
    fn is(&self, sign: u8) -> bool {
        self.kind == Kind::Sign(sign)
    }

    fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'\\') || byte >= 0x80
}

/// How many bytes from the start of the next token on belong to it.
fn length_of(rest: &[u8], follows_value: bool, has_line_comments: bool) -> (Option<Kind>, usize) {
    let until = |ends: &dyn Fn(usize) -> bool, from: usize| {
        (from..rest.len())
            .find(|at| ends(*at))
            .unwrap_or(rest.len())
    };
    let word = |from: usize| until(&|at| !is_word(rest[at]), from);
    let next = rest.get(1).copied().unwrap_or(0);
    let starts_number = |at: usize| {
        let byte = |at: usize| rest.get(at).copied().unwrap_or(0);
        byte(at).is_ascii_digit() || (byte(at) == b'.' && byte(at + 1).is_ascii_digit())
    };
    match rest[0] {
        byte if byte.is_ascii_whitespace() => (None, 1),
        b'/' if next == b'*' => {
            let end = until(&|at| rest[at..].starts_with(b"*/"), 2);
            (None, (end + 2).min(rest.len()))
        }
        b'/' if next == b'/' && has_line_comments => (None, until(&|at| rest[at] == b'\n', 2)),
        quote @ (b'"' | b'\'') => {
            let mut at = 1;
            while at < rest.len() && rest[at] != quote && rest[at] != b'\n' {
                at += if rest[at] == b'\\' { 2 } else { 1 };
            }
            (Some(Kind::Text), (at + 1).min(rest.len()))
        }
        b'#' if is_word(next) => (Some(Kind::Hash), word(1)),
        sign if starts_number(0)
            || (matches!(sign, b'+' | b'-') && !follows_value && starts_number(1)) =>
        {
            let end = until(&|at| !(rest[at].is_ascii_digit() || rest[at] == b'.'), 1);
            let end = if rest.get(end) == Some(&b'%') {
                end + 1
            } else {
                word(end)
            };
            (Some(Kind::Number), end)
        }
        b'$' | b'@' if is_word(next) => (Some(Kind::Word), word(1)),
        byte if is_word(byte) => {
            let end = word(0);
            if rest[..end].eq_ignore_ascii_case(b"url") && rest.get(end) == Some(&b'(') {
                let end = until(&|at| rest[at] == b')', end);
                return (Some(Kind::Text), (end + 1).min(rest.len()));
            }
            (Some(Kind::Word), end)
        }
        sign => (Some(Kind::Sign(sign)), 1),
    }
}

fn tokens(text: &str, has_line_comments: bool) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let mut tokens: Vec<Token<'_>> = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let follows_value = tokens.last().is_some_and(|last| {
            last.end() == start && !matches!(last.kind, Kind::Sign(sign) if sign != b')')
        });
        let (kind, length) = length_of(&bytes[start..], follows_value, has_line_comments);
        if let Some(kind) = kind {
            tokens.push(Token {
                kind,
                text: &text[start..start + length],
                start,
            });
        }
        start += length;
    }
    tokens
}

fn in_styles(text: &Text, has_line_comments: bool) -> Vec<Swatch> {
    let lines: Vec<String> = text
        .lines()
        .iter()
        .map(|line| String::from_utf16_lossy(line))
        .collect();
    let whole = lines.join("\n");
    let tokens = tokens(&whole, has_line_comments);
    let mut found: Vec<(usize, Color)> = Vec::new();
    let (mut start, mut depth, mut inserted) = (0, 0_usize, 0_usize);
    for (index, token) in tokens.iter().enumerate() {
        match token.kind {
            // What is written into a name: `#{...}` and `@{...}`.
            Kind::Sign(b'{')
                if index > 0 && matches!(tokens[index - 1].kind, Kind::Sign(b'#' | b'@')) =>
            {
                inserted += 1
            }
            Kind::Sign(b'}') if inserted > 0 => inserted -= 1,
            Kind::Sign(b'(') => depth += 1,
            Kind::Sign(b')') => depth = depth.saturating_sub(1),
            Kind::Sign(sign @ (b'{' | b'}')) | Kind::Sign(sign @ b';')
                if depth == 0 || sign != b';' =>
            {
                find_in_statement(&tokens[start..index], sign == b'{', &mut found);
                start = index + 1;
                depth = 0;
            }
            _ => {}
        }
    }
    find_in_statement(&tokens[start..], false, &mut found);
    // They are in the order of the text, so each place is counted from the one before.
    let (mut read, mut place) = (0, Position::new(1, 1));
    let found = found.into_iter().take(MOST).map(|(offset, color)| {
        let between = &whole[read..offset];
        read = offset;
        let last_line = between.rsplit('\n').next().unwrap_or(between);
        if last_line.len() < between.len() {
            place.line += between.matches('\n').count();
            place.column = 1;
        }
        place.column += last_line.encode_utf16().count();
        swatch(place, color)
    });
    found.collect()
}

/// The rules whose words are an expression.
const WITH_VALUES: [&str; 13] = [
    "@include",
    "@return",
    "@if",
    "@else",
    "@while",
    "@each",
    "@for",
    "@debug",
    "@warn",
    "@error",
    "@mixin",
    "@function",
    "@log",
];

/// `opens` is for one that a block follows.
fn find_in_statement(statement: &[Token<'_>], opens: bool, found: &mut Vec<(usize, Color)>) {
    let Some(first) = statement.first() else {
        return;
    };
    let colon = statement.iter().position(|token| token.is(b':'));
    let is_rule = first.kind == Kind::Word && first.text.starts_with('@');
    if first.text == "@supports" {
        return find_in_conditions(statement, found);
    }
    if matches!(first.text, "@use" | "@forward") {
        // What the variables of the other file are set to.
        let with = statement.iter().position(|token| token.text == "with");
        return with.map_or((), |with| find_in_values(&statement[with + 1..], found));
    }
    let values = match colon {
        _ if is_rule && WITH_VALUES.contains(&first.text) => 1,
        // A variable of Less. The other rules have no colors in them.
        Some(1) if is_rule && !opens => 2,
        _ if is_rule => return,
        _ if opens => return find_in_selector(statement, found),
        Some(colon) => colon + 1,
        // A call of a mixin of Less.
        None if first.is(b'.') || first.kind == Kind::Hash => {
            match statement.iter().position(|token| token.is(b'(')) {
                Some(open) => open + 1,
                None => return,
            }
        }
        None => return,
    };
    find_in_values(&statement[values..], found);
}

/// The values in `(name: value)`, and not what a function such as `selector()` gets. The service forgets a condition that
/// stands in brackets of its own, as in `(not (color: red))`, so that one has no squares.
fn find_in_conditions(rule: &[Token<'_>], found: &mut Vec<(usize, Color)>) {
    let mut depth = 0_usize;
    let mut value = None;
    for (index, token) in rule.iter().enumerate() {
        if token.is(b'(') {
            depth += 1;
            let is_function = index > 0
                && rule[index - 1].kind == Kind::Word
                && !["@supports", "not", "and", "or"].contains(&rule[index - 1].text)
                && rule[index - 1].end() == token.start;
            // In a rule that is still being written, a bracket can stand where the name should.
            let has_value = matches!(rule.get(index + 1..index + 3), Some([name, colon])
                if name.kind == Kind::Word && colon.is(b':'));
            if depth == 1 && has_value && !is_function {
                value = Some(index + 3);
            }
        } else if token.is(b')') {
            depth = depth.saturating_sub(1);
            if depth == 0
                && let Some(start) = value.take()
            {
                find_in_values(&rule[start..index], found);
            }
        }
    }
    // One that is not closed yet.
    if let Some(start) = value {
        find_in_values(&rule[start..], found);
    }
}

/// The value an attribute has to have, what is written into a name, and what a mixin of Less takes when it gets nothing.
fn find_in_selector(selector: &[Token<'_>], found: &mut Vec<(usize, Color)>) {
    for (index, token) in selector.iter().enumerate() {
        let before = |distance: usize| index.checked_sub(distance).map(|index| &selector[index]);
        let is_value = match (before(2), before(1)) {
            (_, Some(last)) if last.is(b'=') => true,
            (Some(sign), Some(last)) if last.is(b'{') => sign.is(b'#'),
            (Some(name), Some(last)) if last.is(b':') => name.text.starts_with('@'),
            _ => false,
        };
        if is_value {
            find_in_values(std::slice::from_ref(token), found);
        }
    }
}

fn find_in_values(values: &[Token<'_>], found: &mut Vec<(usize, Color)>) {
    let mut depth = 0_usize;
    for (index, token) in values.iter().enumerate() {
        let rest = &values[index + 1..];
        let is_call = rest
            .first()
            .is_some_and(|next| next.is(b'(') && next.start == token.end());
        let color = match token.kind {
            Kind::Sign(b'(') => {
                depth += 1;
                None
            }
            Kind::Sign(b')') => {
                depth = depth.saturating_sub(1);
                None
            }
            Kind::Hash => from_digits(&token.text.as_bytes()[1..]),
            Kind::Word if is_call => from_function(token.text, &rest[1..]),
            Kind::Word => {
                // The name of an entry in a map is no color.
                let is_key = depth > 0 && rest.first().is_some_and(|next| next.is(b':'));
                let is_class = index > 0
                    && values[index - 1].is(b'.')
                    && values[index - 1].end() == token.start;
                (!is_key && !is_class).then(|| named(token.text)).flatten()
            }
            _ => None,
        };
        if let Some(color) = color {
            found.push((token.start, color));
        }
    }
}

fn named(name: &str) -> Option<Color> {
    let name = name.to_ascii_lowercase();
    let index = NAMES
        .binary_search_by_key(&name.as_str(), |(name, _)| name)
        .ok()?;
    let color = NAMES[index].1;
    let part = |shift: u32| f64::from((color >> shift) & 0xFF) / 255.0;
    Some([part(16), part(8), part(0), 1.0])
}

/// `getColorValue` for a function, given what comes after its bracket.
fn from_function(name: &str, rest: &[Token<'_>]) -> Option<Color> {
    let end = rest.iter().position(|token| token.is(b')'))?;
    let given = &rest[..end];
    let mut values: Vec<&str> = Vec::new();
    if given.iter().any(|token| token.is(b',')) {
        for piece in given.split(|token| token.is(b',')) {
            let [value] = piece else {
                return None;
            };
            values.push(value.text);
        }
    } else {
        values.extend(given.iter().enumerate().filter_map(|(index, token)| {
            // The one before how much of the color shows.
            (index != 3 || !token.is(b'/')).then_some(token.text)
        }));
    }
    let (&[first, second, third], more) = values.split_first_chunk::<3>()?;
    let alpha = match more {
        [] => 1.0,
        [alpha] => share(alpha, 1.0)?,
        _ => return None,
    };
    match name {
        "rgb" | "rgba" => Some([
            share(first, 255.0)?,
            share(second, 255.0)?,
            share(third, 255.0)?,
            alpha,
        ]),
        "hsl" | "hsla" => Some(from_hue(
            angle(first)?,
            share(second, 100.0)?,
            share(third, 100.0)?,
            alpha,
        )),
        "hwb" => {
            let (hue, white, black) = (angle(first)?, share(second, 100.0)?, share(third, 100.0)?);
            if white + black >= 1.0 {
                let gray = white / (white + black);
                return Some([gray, gray, gray, alpha]);
            }
            let [red, green, blue, alpha] = from_hue(hue, 1.0, 0.5, alpha);
            let mixed = |part: f64| part * (1.0 - white - black) + white;
            Some([mixed(red), mixed(green), mixed(blue), alpha])
        }
        _ => None,
    }
}

/// A number with nothing after it that is not said.
fn number(text: &str) -> Option<f64> {
    let is_plain = |byte: u8| byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-');
    (text.bytes().all(is_plain) && !text.ends_with('.')).then(|| text.parse().ok())?
}

/// A number as a part of a whole, which a percent sign sets to 100.
fn share(text: &str, whole: f64) -> Option<f64> {
    let share = match text.strip_suffix('%') {
        Some(percent) => number(percent)? / 100.0,
        None => number(text)? / whole,
    };
    (0.0..=1.0).contains(&share).then_some(share)
}

fn angle(text: &str) -> Option<f64> {
    let units = [
        ("grad", 0.9),
        ("turn", 360.0),
        ("deg", 1.0),
        ("rad", 180.0 / std::f64::consts::PI),
    ];
    let with_unit = units
        .iter()
        .find_map(|(unit, factor)| Some(number(text.strip_suffix(unit)?)? * factor));
    Some(with_unit.or_else(|| number(text))? % 360.0)
}

/// `colorFromHSL`. The hue is in degrees.
fn from_hue(hue: f64, saturation: f64, lightness: f64, alpha: f64) -> Color {
    if saturation == 0.0 {
        return [lightness, lightness, lightness, alpha];
    }
    let high = if lightness <= 0.5 {
        lightness * (saturation + 1.0)
    } else {
        lightness + saturation - lightness * saturation
    };
    let low = lightness * 2.0 - high;
    let part = |sixth: f64| {
        let sixth = sixth.rem_euclid(6.0);
        if sixth < 1.0 {
            (high - low) * sixth + low
        } else if sixth < 3.0 {
            high
        } else if sixth < 4.0 {
            (high - low) * (4.0 - sixth) + low
        } else {
            low
        }
    };
    let hue = hue / 60.0;
    [part(hue + 2.0), part(hue), part(hue - 2.0), alpha]
}

const NAMES: [(&str, u32); 148] = [
    ("aliceblue", 0xF0F8FF),
    ("antiquewhite", 0xFAEBD7),
    ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2),
    ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0),
    ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B),
    ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xA9A9A9),
    ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F),
    ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222),
    ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xADFF2F),
    ("grey", 0x808080),
    ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90),
    ("lightgrey", 0xD3D3D3),
    ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0),
    ("lime", 0x00FF00),
    ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD),
    ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370D8),
    ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA),
    ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080),
    ("oldlace", 0xFDF5E6),
    ("olive", 0x808000),
    ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500),
    ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xD87093),
    ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F),
    ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xFF0000),
    ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C),
    ("teal", 0x008080),
    ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

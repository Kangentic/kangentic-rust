//! `Date.parse`, which reads much more than the ISO form that `shared-domain` has.
//!
//! What is no ISO date goes to a parser that only looks at the kinds of words and numbers in a text. Every
//! browser has one, and the standard leaves it open. This is V8's: the date of an HTTP header, of `git log`
//! or `11/20/2026 5 pm` all work.

use std::iter::Peekable;
use std::str::Chars;
use std::sync::LazyLock;

use jiff::ToSpan as _;
use jiff::civil::Date;
use jiff::tz::{Offset, TimeZone};
use kangentic_shared_domain::js::{self, is_space};
use regex::Regex;

use crate::js::pattern;

/// `Date.parse(text)`, as milliseconds since 1970. `None` for `NaN`.
pub fn parse_date(text: &str, zone: &TimeZone) -> Option<i64> {
    static SHORT_OFFSET: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^([+-]?[0-9-]+T[0-9:.]+[+-][0-9]{2})([0-9]{2})$"));
    let iso = match SHORT_OFFSET.captures(text) {
        Some(parts) => format!("{}:{}", &parts[1], &parts[2]),
        None => text.to_owned(),
    };
    // There is no year -0. What follows it is still read.
    let words = text.strip_prefix("-000000").unwrap_or(text);
    js::parse_date(&iso, zone)
        .or_else(|| parse_long_year(&iso, zone))
        .or_else(|| parse_legacy(words, zone))
        .filter(|time| time.abs() <= LAST_MS)
}

/// An ISO date whose year has a sign and six digits.
fn parse_long_year(text: &str, zone: &TimeZone) -> Option<i64> {
    static LONG_YEAR: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([+-][0-9]{6})(.*)$"));
    let parts = LONG_YEAR.captures(text)?;
    if &parts[1] == "-000000" {
        return None;
    }
    let year: i64 = parts[1].parse().ok()?;
    let (year, cycles) = (2000 + year.rem_euclid(400), year.div_euclid(400) - 5);
    Some(js::parse_date(&format!("{year}{}", &parts[2]), zone)? + cycles * CYCLE_MS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    /// How many hours it adds: `am`, `pm`.
    HalfDay(i64),
    Month(i64),
    /// How many hours it is ahead of UTC.
    Zone(i64),
    /// `z`, which is UTC and may follow a time directly.
    Zulu,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Number { value: i64, length: usize },
    Word(Word),
    Symbol(char),
    Space,
}

struct Scanner<'text> {
    characters: Peekable<Chars<'text>>,
}

fn word_of(word: &str) -> Word {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let word = word.to_ascii_lowercase();
    // Only the first three letters of a month count.
    if let Some(month) = MONTHS.iter().position(|month| word.starts_with(month)) {
        return Word::Month(month as i64 + 1);
    }
    match word.as_str() {
        "am" => Word::HalfDay(0),
        "pm" => Word::HalfDay(12),
        "z" => Word::Zulu,
        "ut" | "utc" | "gmt" => Word::Zone(0),
        "edt" => Word::Zone(-4),
        "est" | "cdt" => Word::Zone(-5),
        "cst" | "mdt" => Word::Zone(-6),
        "mst" | "pdt" => Word::Zone(-7),
        "pst" => Word::Zone(-8),
        _ => Word::Unknown,
    }
}

impl Iterator for Scanner<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let characters = &mut self.characters;
        let first = characters.next()?;
        if first.is_ascii_digit() {
            let mut digits = first.to_string();
            while let Some(digit) = characters.next_if(char::is_ascii_digit) {
                digits.push(digit);
            }
            // Past nine digits the original only counts them.
            let significant = digits.trim_start_matches('0');
            let kept = &significant[..significant.len().min(9)];
            return Some(Token::Number {
                value: kept.parse().unwrap_or_default(),
                length: digits.len(),
            });
        }
        if is_space(first) {
            return Some(Token::Space);
        }
        if first >= 'A' {
            let mut word = first.to_string();
            while let Some(letter) =
                characters.next_if(|letter| *letter >= 'A' && !is_space(*letter))
            {
                word.push(letter);
            }
            return Some(Token::Word(word_of(&word)));
        }
        if first == '(' {
            let mut depth = 1;
            while depth > 0
                && let Some(character) = characters.next()
            {
                match character {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
            }
        }
        Some(Token::Symbol(first))
    }
}

/// The hour, the minute, the second and the millisecond, as far as they were read.
#[derive(Default)]
struct Time {
    parts: Vec<i64>,
    half_day: Option<i64>,
}

impl Time {
    fn add(&mut self, part: i64) -> Option<()> {
        (self.parts.len() < 4).then(|| self.parts.push(part))
    }

    /// Adds the last part. The rest is zero.
    fn finish(&mut self, part: i64) -> Option<()> {
        self.add(part)?;
        self.parts.resize(4, 0);
        Some(())
    }

    fn expects(&self, part: i64) -> bool {
        match self.parts.len() {
            1 | 2 => part < 60,
            3 => part < 1000,
            _ => false,
        }
    }

    /// The milliseconds since midnight.
    fn of_day(mut self) -> Option<i64> {
        self.parts.resize(4, 0);
        let &[mut hour, minute, second, millisecond] = self.parts.as_slice() else {
            return None;
        };
        if let Some(half_day) = self.half_day {
            if hour > 12 {
                return None;
            }
            hour = hour % 12 + half_day;
        }
        let is_midnight = hour == 24 && minute == 0 && second == 0 && millisecond == 0;
        let is_time = hour < 24 && minute < 60 && second < 60 && millisecond < 1000;
        (is_midnight || is_time)
            .then_some(((hour * 60 + minute) * 60 + second) * 1000 + millisecond)
    }
}

/// How far the time is ahead of UTC. There is none for a time of the computer's own zone.
#[derive(Default)]
struct Ahead {
    sign: Option<i64>,
    hour: Option<i64>,
    minute: Option<i64>,
}

impl Ahead {
    fn milliseconds(&self) -> Option<i64> {
        let minutes = self.hour.unwrap_or_default() * 60 + self.minute.unwrap_or_default();
        Some(self.sign? * minutes * 60 * 1000)
    }
}

/// How long the calendar takes to repeat, weekdays included: 400 years.
pub(crate) const CYCLE_MS: i64 = 146_097 * 24 * 60 * 60 * 1000;
/// The furthest a JavaScript date goes from 1970, both ways.
pub(crate) const LAST_MS: i64 = 8_640_000_000_000_000;

#[derive(Default)]
struct Day {
    parts: Vec<i64>,
    month: Option<i64>,
}

impl Day {
    fn add(&mut self, part: i64) -> Option<()> {
        (self.parts.len() < 3).then(|| self.parts.push(part))
    }

    /// The first day of the month, the day in it, and how many cycles of the calendar to add. `31` counts
    /// in every month.
    fn date(mut self) -> Option<(Date, i64, i64)> {
        let is_day = |part: i64| (1..=31).contains(&part);
        if self.parts.is_empty() {
            return None;
        }
        // The year counts as given only when there were three parts, or two beside the month's name. A
        // missing one is 1, and so the year 2001.
        self.parts.resize(3, 1);
        let &[first, second, third] = self.parts.as_slice() else {
            return None;
        };
        let (year, month, day) = match self.month {
            Some(month) if is_day(first) => (second, month, first),
            Some(month) => (first, month, second),
            None if is_day(first) => (third, first, second),
            None => (first, second, third),
        };
        let year = match year {
            0..=49 => year + 2000,
            50..=99 => year + 1900,
            _ => year,
        };
        // JavaScript goes on after the year 9999, where `Date` ends, and stops in 275760.
        let (year, cycles) = match year {
            0..=9998 => (year, 0),
            9999..=275_760 => (2000 + year % 400, year / 400 - 5),
            _ => return None,
        };
        let start = Date::new(year.try_into().ok()?, month.try_into().ok()?, 1).ok()?;
        is_day(day).then_some((start, day, cycles))
    }
}

/// `ReadMilliseconds`: the digits after the dot, of which three count.
const fn milliseconds(value: i64, length: usize) -> i64 {
    match length {
        1 => value * 100,
        2 => value * 10,
        3 => value,
        _ => {
            let length = if length > 9 { 9 } else { length };
            value / 10_i64.pow(length as u32 - 3)
        }
    }
}

fn parse_legacy(text: &str, zone: &TimeZone) -> Option<i64> {
    let (mut time, mut day, mut ahead) = (Time::default(), Day::default(), Ahead::default());
    let mut has_read_number = false;
    let mut tokens = Scanner {
        characters: text.chars().peekable(),
    }
    .peekable();
    while let Some(token) = tokens.next() {
        match token {
            Token::Number { value, .. } => {
                has_read_number = true;
                if tokens.next_if_eq(&Token::Symbol(':')).is_some() {
                    if tokens.next_if_eq(&Token::Symbol(':')).is_some() {
                        // `5::` is five o'clock.
                        if !time.parts.is_empty() {
                            return None;
                        }
                        time.add(value)?;
                        time.add(0)?;
                    } else {
                        time.add(value)?;
                        tokens.next_if_eq(&Token::Symbol('.'));
                    }
                } else if tokens.next_if_eq(&Token::Symbol('.')).is_some() && time.expects(value) {
                    time.add(value)?;
                    let Some(Token::Number { value, length }) = tokens.next() else {
                        return None;
                    };
                    time.finish(milliseconds(value, length))?;
                } else if ahead.hour.is_some() && ahead.minute.is_none() && value < 60 {
                    ahead.minute = Some(value);
                } else if time.expects(value) {
                    time.finish(value)?;
                    let may_follow = matches!(
                        tokens.peek(),
                        None | Some(
                            Token::Space | Token::Word(Word::Zulu) | Token::Symbol('+' | '-')
                        )
                    );
                    if !may_follow {
                        return None;
                    }
                } else {
                    day.add(value)?;
                    tokens.next_if_eq(&Token::Symbol('-'));
                }
            }
            Token::Word(Word::HalfDay(hours)) if !time.parts.is_empty() => {
                time.half_day = Some(hours)
            }
            Token::Word(Word::Month(month)) => {
                day.month = Some(month);
                tokens.next_if_eq(&Token::Symbol('-'));
            }
            Token::Word(word @ (Word::Zone(_) | Word::Zulu)) if has_read_number => {
                let hours = if let Word::Zone(hours) = word {
                    hours
                } else {
                    0
                };
                ahead = Ahead {
                    sign: Some(if hours < 0 { -1 } else { 1 }),
                    hour: Some(hours.abs()),
                    minute: Some(0),
                };
            }
            // A word before the first number says nothing, such as the name of the day.
            Token::Word(_) => {
                if has_read_number || matches!(tokens.peek(), Some(Token::Number { .. })) {
                    return None;
                }
            }
            Token::Symbol(sign @ ('+' | '-'))
                if !time.parts.is_empty() || (ahead.hour, ahead.minute) == (Some(0), Some(0)) =>
            {
                ahead.sign = Some(if sign == '-' { -1 } else { 1 });
                let number = tokens.next_if(|token| matches!(token, Token::Number { .. }));
                let (value, length) = match number {
                    Some(Token::Number { value, length }) => (value, length),
                    _ => (0, 0),
                };
                has_read_number = true;
                (ahead.hour, ahead.minute) = match length {
                    _ if tokens.peek() == Some(&Token::Symbol(':')) => (Some(value), None),
                    1 | 2 => (Some(value), Some(0)),
                    3 | 4 => (Some(value / 100), Some(value % 100)),
                    _ => return None,
                };
            }
            Token::Symbol('+' | '-' | ')') if has_read_number => return None,
            Token::Symbol(_) | Token::Space => {}
        }
    }
    let (start, day, cycles) = day.date()?;
    let start = start.at(0, 0, 0, 0);
    let since_start = (day - 1) * 24 * 60 * 60 * 1000 + time.of_day()?;
    if let Some(ahead) = ahead.milliseconds() {
        let start = Offset::UTC.to_timestamp(start).ok()?.as_millisecond();
        return Some(start + since_start - ahead + cycles * CYCLE_MS);
    }
    // For a time the clock skips or shows twice, JavaScript takes the offset from before the change.
    let local = start.checked_add(since_start.milliseconds()).ok()?;
    let moment = zone.to_ambiguous_timestamp(local).compatible().ok()?;
    Some(moment.as_millisecond() + cycles * CYCLE_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dates_as_the_original_does() {
        for name in ["dates", "dates-new-york"] {
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name) {
                let zone = if name == "dates" {
                    "UTC"
                } else {
                    "America/New_York"
                };
                let zone = TimeZone::get(zone).unwrap();
                case.assert_returns(&parse_date(&case.argument::<String>(0), &zone));
            }
        }
    }

    proptest::proptest! {
        #[test]
        fn never_panics(text in r"[0-9a-zA-Z:.+() /-]{0,40}") {
            parse_date(&text, &TimeZone::UTC);
        }
    }
}

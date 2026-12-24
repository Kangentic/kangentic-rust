//! The JavaScript text and number rules the originals rely on.

/// What `\s` and `trim()` count as a space. Unlike Rust, they take U+FEFF and leave U+0085.
pub(crate) const fn is_space(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// The characters `.` does not match, and `^` and `$` stop at with the `m` flag.
pub(crate) const fn is_line_break(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `text.trim()`.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `Number(text)`, or `None` for NaN.
pub(crate) fn number(text: &str) -> Option<f64> {
    let text = trim(text);
    if text.is_empty() {
        return Some(0.0);
    }
    for (prefixes, radix) in [(["0x", "0X"], 16_u32), (["0o", "0O"], 8), (["0b", "0B"], 2)] {
        if let Some(digits) = prefixes.iter().find_map(|prefix| text.strip_prefix(prefix)) {
            let value = digits.chars().try_fold(0.0_f64, |value, digit| {
                Some(value.mul_add(f64::from(radix), f64::from(digit.to_digit(radix)?)))
            });
            return value.filter(|_| !digits.is_empty());
        }
    }
    match text.strip_prefix(['+', '-']).unwrap_or(text) {
        "Infinity" if text.starts_with('-') => Some(f64::NEG_INFINITY),
        "Infinity" => Some(f64::INFINITY),
        // Rust also reads "inf" and "nan", which JavaScript does not.
        digits
            if digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || b"+-.eE".contains(&byte)) =>
        {
            text.parse().ok()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values Node 24 gives for `Number(text)`.
    #[test]
    fn reads_numbers_as_javascript_does() {
        for (text, expected) in [
            ("", Some(0.0)),
            (" 5\n", Some(5.0)),
            ("1.", Some(1.0)),
            (".5", Some(0.5)),
            ("+1e3", Some(1000.0)),
            ("0x1F", Some(31.0)),
            ("0b101", Some(5.0)),
            ("-Infinity", Some(f64::NEG_INFINITY)),
            ("inf", None),
            ("nan", None),
            ("-0x1", None),
            ("0x", None),
            (".", None),
            ("5%", None),
            ("1_000", None),
        ] {
            assert_eq!(number(text), expected, "{text:?}");
        }
    }
}

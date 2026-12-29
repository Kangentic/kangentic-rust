//! `git-quoted-path.ts`: the paths git puts in quotes, because of a character in them.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

const QUOTED_FIELD: &str = r#""(?:[^"\\]|\\.)*""#;

static WHOLE_QUOTED_PATH: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(&format!("^{QUOTED_FIELD}$"), ""));
static QUOTED_STAT_RENAME: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        &format!("^({QUOTED_FIELD}|.+?) => ({QUOTED_FIELD}|.+)$"),
        "",
    )
});

/// `unquoteGitPath(quotedPath)`
#[must_use]
pub fn unquote_git_path(quoted_path: &str) -> String {
    let body = quoted_path
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    let Some(mut rest) = body else {
        return quoted_path.to_owned();
    };
    let mut bytes = Vec::with_capacity(rest.len());
    while let Some(backslash) = rest.find('\\') {
        append(&mut bytes, &rest[..backslash]);
        rest = &rest[backslash + 1..];
        let Some(escaped) = rest.chars().next() else {
            bytes.push(b'\\');
            break;
        };
        if let Some(byte) = simple_escape(escaped) {
            bytes.push(byte);
            rest = &rest[1..];
        } else if let Some(byte) = octal_escape(rest) {
            bytes.push(byte);
            rest = &rest[3..];
        } else {
            // The character after an escape git does not write is kept as it is.
            let (kept, after) = rest.split_at(escaped.len_utf8());
            append(&mut bytes, kept);
            rest = after;
        }
    }
    append(&mut bytes, rest);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The original encodes one UTF-16 unit at a time, so an emoji inside a quoted path comes out as two U+FFFD.
/// Git writes one there when `core.quotepath` is off. Kept as it is.
fn append(bytes: &mut Vec<u8>, text: &str) {
    for character in text.chars() {
        if character.len_utf16() == 2 {
            bytes.extend_from_slice("\u{FFFD}\u{FFFD}".as_bytes());
        } else {
            bytes.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
}

fn simple_escape(escaped: char) -> Option<u8> {
    Some(match escaped {
        'a' => 0x07,
        'b' => 0x08,
        't' => b'\t',
        'n' => b'\n',
        'v' => 0x0B,
        'f' => 0x0C,
        'r' => b'\r',
        '\\' => b'\\',
        '"' => b'"',
        _ => return None,
    })
}

/// Three octal digits. A number past one byte loses its top, as it does in a `Buffer`.
fn octal_escape(text: &str) -> Option<u8> {
    let digits = text.as_bytes().first_chunk::<3>()?;
    digits.iter().try_fold(0_u8, |value, digit| {
        matches!(digit, b'0'..=b'7').then(|| value.wrapping_shl(3) | (digit - b'0'))
    })
}

/// `unquoteGitStatPath(statPath)`: a path of `git diff --stat`, or the two of a rename.
#[must_use]
pub fn unquote_git_stat_path(stat_path: &str) -> String {
    if WHOLE_QUOTED_PATH.is_match(stat_path) {
        return unquote_git_path(stat_path);
    }
    let rename = QUOTED_STAT_RENAME.captures(stat_path);
    let sides = rename
        .as_ref()
        .and_then(|rename| Some((rename.get(1)?.as_str(), rename.get(2)?.as_str())));
    match sides {
        Some((old, new)) if old.starts_with('"') || new.starts_with('"') => {
            format!("{} => {}", unquote_git_path(old), unquote_git_path(new))
        }
        _ => stat_path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::load_all;

    #[test]
    fn reads_quoted_paths() {
        for case in load_all(&["unquote-path", "random-quoted-path"]) {
            case.assert_returns(&unquote_git_path(&case.argument::<String>(0)));
        }
        for case in load_all(&["unquote-stat-path", "random-quoted-stat-path"]) {
            case.assert_returns(&unquote_git_stat_path(&case.argument::<String>(0)));
        }
    }
}

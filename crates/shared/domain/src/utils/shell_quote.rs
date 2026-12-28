//! Which shell a name means, and a text in that shell's quotes.

use std::sync::LazyLock;

use regex::Regex;

use crate::js;

/// The last part of a path in small letters, without `.exe`.
fn program_name(path: &str) -> String {
    let path = path.to_lowercase();
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

#[must_use]
pub fn is_cmd_shell(shell_name: &str) -> bool {
    program_name(shell_name) == "cmd"
}

/// Windows PowerShell or PowerShell 7. Not a WSL distribution named after one.
#[must_use]
pub fn is_powershell_shell(shell_name: &str) -> bool {
    if is_nushell_shell(shell_name) || is_fish_shell(shell_name) {
        return false;
    }
    let lower = shell_name.to_lowercase();
    !lower.starts_with("wsl") && (lower.contains("powershell") || lower.contains("pwsh"))
}

/// Everything but cmd and PowerShell. As in the original, `cmd` anywhere in the path is enough to say no.
#[must_use]
pub fn is_unix_like_shell(shell_name: &str) -> bool {
    is_nushell_shell(shell_name)
        || is_fish_shell(shell_name)
        || (!shell_name.to_lowercase().contains("cmd") && !is_powershell_shell(shell_name))
}

/// The shell's program: `nu` for `C:\Tools\NU.exe`.
#[must_use]
pub fn shell_program_name(shell_name: &str) -> String {
    program_name(js::trim(shell_name))
}

#[must_use]
pub fn is_nushell_shell(shell_name: &str) -> bool {
    shell_program_name(shell_name) == "nu"
}

#[must_use]
pub fn is_fish_shell(shell_name: &str) -> bool {
    shell_program_name(shell_name) == "fish"
}

/// The text in nushell's double quotes. A line break is `\n` whichever kind it was.
#[must_use]
pub fn quote_for_nushell(text: &str) -> String {
    let escaped = text
        .replace('\\', r"\\")
        .replace('"', "\\\"")
        .replace("\r\n", r"\n")
        .replace(['\n', '\r'], r"\n")
        .replace('\t', r"\t");
    format!("\"{escaped}\"")
}

/// The text in fish's single quotes.
#[must_use]
pub fn quote_for_fish(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

/// Whether every shell reads the text as one word with no quotes.
#[must_use]
pub fn is_bare_shell_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_./:-".contains(&byte))
}

/// The text on one line, as it can be typed into a terminal.
#[must_use]
pub fn sanitize_for_pty(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for character in text.chars() {
        let space = matches!(character, '\r' | '\n' | '\t' | ' ');
        if !space {
            line.push(character);
        } else if !line.ends_with(' ') {
            line.push(' ');
        }
    }
    js::trim(&line).to_owned()
}

/// The curly double quotes that end a PowerShell string as `"` does.
pub const POWERSHELL_CURLY_DOUBLE_QUOTES: [char; 3] = ['\u{201C}', '\u{201D}', '\u{201E}'];
/// The quotes that end a PowerShell string as `'` does.
const POWERSHELL_SINGLE_QUOTES: [char; 5] = ['\'', '\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'];

fn double(text: &str, doubled: &[char]) -> String {
    let mut written = String::with_capacity(text.len());
    for character in text.chars() {
        if doubled.contains(&character) {
            written.push(character);
        }
        written.push(character);
    }
    written
}

/// The inside of a PowerShell `'...'`.
#[must_use]
pub fn escape_for_powershell_single_quoted(text: &str) -> String {
    double(text, &POWERSHELL_SINGLE_QUOTES)
}

/// The inside of a `"..."` for cmd or PowerShell. A `"` becomes a `'`, the one form both deliver whole.
#[must_use]
pub fn escape_for_double_quoted_shell(text: &str, is_cmd: bool) -> String {
    let text = text.replace('"', "'");
    if is_cmd {
        // The program would read a backslash before the closing quote as its escape.
        let backslashes = text.len() - text.trim_end_matches('\\').len();
        return text + &"\\".repeat(backslashes);
    }
    let [left, right, low] = POWERSHELL_CURLY_DOUBLE_QUOTES;
    double(&text, &['`', left, right, low]).replace('$', "`$")
}

/// Text inside cmd's quotes with each `%` taken out of them, so cmd puts in no variable.
#[must_use]
pub fn escape_percent_for_cmd(quoted_content: &str) -> String {
    static PERCENT: LazyLock<Regex> = LazyLock::new(|| js::pattern(r"(\\*)%"));
    PERCENT
        .replace_all(quoted_content, "${1}${1}\"^%\"")
        .into_owned()
}

/// A program's path in quotes at the start of a cmd command line.
#[must_use]
pub fn quote_cmd_executable(executable_path: &str) -> String {
    format!("\"{}\"", escape_percent_for_cmd(executable_path))
}

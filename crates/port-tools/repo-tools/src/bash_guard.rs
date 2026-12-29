//! A hook of Claude Code before each tool: it blocks chained and piped Bash commands. It reads what the hook
//! gets as JSON from stdin, prints a deny decision when the command may not run, and says nothing otherwise,
//! which allows it.

use std::io::Read;

use serde_json::{Value, json};

use crate::patterns::pattern;

const FORBIDDEN: [&str; 6] = ["&&", "||", " | ", "; ", "2>/dev/null", "2>&1"];
/// Command substitution runs a second command. Bash expands it everywhere but inside single quotes.
const FORBIDDEN_UNLESS_SINGLE_QUOTED: [&str; 2] = ["`", "$("];

const SAVED_TOOL_RESULT: &str = r"[\\/]projects[\\/].+[\\/]tool-results[\\/]";
const TEXT_READER: &str = r#"^\s*(?:(?:env|command|[A-Za-z_][A-Za-z0-9_]*=(?:"[^"]*"|'[^']*'|[^\s"'])*)\s+)*(?:[^\s"']*/)?(?:sed|awk|cat|head|tail|less|more|grep|rg)(?:\.exe)?\s"#;
const UNREAD_SED_SCRIPT: &str = r#"^\s*sed\s[^']*"[^"]*\$\s[^"]*""#;
const LINKED_FOLDER: &str = r"(?-u:\b)node_modules[\\/]";
const PRINTS_ALL_VARIABLES: &str = r#"^\s*(?:(?:[^\s"']*/)?(?:env|printenv)(?:\.exe)?|set|export(?:\s+-p)?|declare\s+-[px]+)\s*(?:>.*)?$"#;

/// The first pattern found outside of quotes, or for `FORBIDDEN_UNLESS_SINGLE_QUOTED` anywhere but in single quotes.
fn find_forbidden(command: &str) -> Option<&'static str> {
    let bytes = command.as_bytes();
    let (mut in_single, mut in_double) = (false, false);
    let mut index = 0;
    while index < bytes.len() {
        let rest = &bytes[index..];
        let found = |patterns: &[&'static str]| {
            patterns
                .iter()
                .copied()
                .find(|one| rest.starts_with(one.as_bytes()))
        };
        match bytes[index] {
            // It makes the next character literal, except inside single quotes, where it is one itself.
            b'\\' if !in_single => index += 1,
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            _ if in_single => {}
            _ => {
                if let Some(one) = found(&FORBIDDEN_UNLESS_SINGLE_QUOTED) {
                    return Some(one);
                }
                if !in_double && let Some(one) = found(&FORBIDDEN) {
                    return Some(one);
                }
            }
        }
        index += 1;
    }
    None
}

/// Why `command` may not run, or none when it may.
pub fn deny_reason(command: &str) -> Option<String> {
    if let Some(found) = find_forbidden(command) {
        let label = found.trim();
        return Some(if FORBIDDEN_UNLESS_SINGLE_QUOTED.contains(&found) {
            format!(
                "Command substitution ({label}) runs a second command, even inside double quotes. \
                 Write the text to a file and pass the file (node <script>, git commit -F <file>), \
                 or use single quotes if the text must stay literal."
            )
        } else {
            format!(
                "Single-command Bash calls only. Found: {label}. \
                 Use separate Bash calls or dedicated tools (Read, Grep, Glob)."
            )
        });
    }
    // Compiling a pattern takes longer than all else here, so a plain word is looked for first.
    if command.contains("tool-results")
        && pattern(TEXT_READER).is_match(command)
        && pattern(SAVED_TOOL_RESULT).is_match(command)
    {
        return Some(
            "A saved tool result is read with Read (offset / limit) or Grep. \
             A shell command on it asks the user for permission every time."
                .into(),
        );
    }
    if command.contains("node_modules")
        && pattern(UNREAD_SED_SCRIPT).is_match(command)
        && pattern(LINKED_FOLDER).is_match(command)
    {
        return Some(
            "Put the sed script in single quotes, or open the file with Read. \
             With a $ and a space in double quotes, sed on node_modules asks the user for permission every time."
                .into(),
        );
    }
    if ["env", "set", "export", "declare"]
        .iter()
        .any(|word| command.contains(word))
        && pattern(PRINTS_ALL_VARIABLES).is_match(command)
    {
        return Some(
            "This prints the owner's keys and tokens into the transcript. Ask for one variable by its name: printenv NAME.".into(),
        );
    }
    None
}

/// What the hook answers to `input`. None allows the command, and so does everything it cannot read.
pub fn answer(input: &str) -> Option<String> {
    // JSON can name half a character, which no text here can hold. The command around it is read all the same.
    let whole = || pattern(r"\\u[dD][89a-fA-F][0-9a-fA-F]{2}").replace_all(input, r"\ufffd");
    let data: Value = serde_json::from_str(input)
        .or_else(|_| serde_json::from_str(&whole()))
        .ok()?;
    if data["tool_name"] != "Bash" {
        return None;
    }
    let reason = deny_reason(data["tool_input"]["command"].as_str()?)?;
    Some(
        json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        } })
        .to_string(),
    )
}

/// Gives what the program ends with.
pub fn run() -> u8 {
    let mut input = Vec::new();
    if std::io::stdin().read_to_end(&mut input).is_ok()
        && let Some(text) = answer(&String::from_utf8_lossy(&input))
    {
        print!("{text}");
    }
    0
}

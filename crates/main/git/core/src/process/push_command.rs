//! `push-command.ts`: the branch a `git push` an agent ran sent its work to.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

use crate::process::git_command_error::GIT_GLOBAL_VALUE_OPTIONS;

/// `HOOK_DETAIL_CAP`: a hook hands over this much of a command, in UTF-16 units.
pub const HOOK_DETAIL_CAP: usize = 2000;

/// Options of `git push` that take the next argument.
const VALUE_OPTIONS: [&str; 5] = ["-o", "--push-option", "--repo", "--receive-pack", "--exec"];

/// Options that push no branch, or more than one.
const NO_SINGLE_BRANCH_OPTIONS: [&str; 8] = [
    "--dry-run",
    "-n",
    "--delete",
    "-d",
    "--tags",
    "--all",
    "--branches",
    "--mirror",
];

static HEX_ID: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^[0-9a-f]{7,64}$", "i"));
static REDIRECT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\d*[<>]", ""));
static BARE_REDIRECT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\d*[<>]+$", ""));

/// `isSafeBranchName(name)`
#[must_use]
pub fn is_safe_branch_name(name: &str) -> bool {
    if name.is_empty() || js::length(name) > 255 || name == "@" || name.starts_with('-') {
        return false;
    }
    let refused = |character: char| {
        character < ' '
            || character == '\u{7F}'
            || js::is_space(character)
            || matches!(character, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
    };
    !(name.contains(refused)
        || ["..", "@{", "//"].iter().any(|part| name.contains(part))
        || name.ends_with(".lock")
        || name.ends_with('.')
        || name.starts_with('/')
        || name.ends_with('/'))
}

/// A word of a command: what it means, and as it was written.
#[derive(Debug, Default)]
struct CommandToken {
    value: String,
    raw: String,
}

/// The commands of a line, each as its words.
#[derive(Default)]
struct Segments {
    segments: Vec<Vec<CommandToken>>,
    tokens: Vec<CommandToken>,
    token: CommandToken,
}

impl Segments {
    fn end_token(&mut self) {
        let token = std::mem::take(&mut self.token);
        if !token.raw.is_empty() {
            self.tokens.push(token);
        }
    }

    fn end_segment(&mut self) {
        self.end_token();
        let tokens = std::mem::take(&mut self.tokens);
        if !tokens.is_empty() {
            self.segments.push(tokens);
        }
    }

    fn take(&mut self, character: char) {
        self.token.raw.push(character);
        self.token.value.push(character);
    }
}

fn split_into_segments(command: &str) -> Vec<Vec<CommandToken>> {
    let mut found = Segments::default();
    let mut quote: Option<char> = None;
    let mut characters = command.chars().peekable();
    while let Some(character) = characters.next() {
        if let Some(open) = quote {
            if character == open {
                found.token.raw.push(character);
                quote = None;
                continue;
            }
            let escaped = characters
                .peek()
                .copied()
                .filter(|next| character == '\\' && open == '"' && "$`\"\\".contains(*next));
            if let Some(escaped) = escaped {
                characters.next();
                found.token.raw.push(character);
                found.take(escaped);
            } else {
                found.take(character);
            }
            continue;
        }
        match character {
            '"' | '\'' => {
                quote = Some(character);
                found.token.raw.push(character);
            }
            '\\' if characters.peek().is_some() => {
                found.token.raw.push(character);
                if let Some(escaped) = characters.next() {
                    found.take(escaped);
                }
            }
            '\n' | ';' => found.end_segment(),
            '&' | '|' if characters.peek() == Some(&character) => {
                characters.next();
                found.end_segment();
            }
            '|' => found.end_segment(),
            '&' => {
                found.end_token();
                found.tokens.push(CommandToken {
                    value: "&".to_owned(),
                    raw: "&".to_owned(),
                });
            }
            _ if js::is_space(character) => found.end_token(),
            _ => found.take(character),
        }
    }
    found.end_segment();
    found.segments
}

fn is_git_executable(token: &str) -> bool {
    let basename = token.rsplit(['/', '\\']).next().unwrap_or(token);
    basename == "git" || basename.to_lowercase() == "git.exe"
}

/// `parsePushedBranch(command, { possiblyTruncated })`. Without being told, a command as long as the cap may
/// have been cut.
#[must_use]
pub fn parse_pushed_branch(command: &str, possibly_truncated: Option<bool>) -> Option<String> {
    let possibly_truncated =
        possibly_truncated.unwrap_or_else(|| js::length(command) >= HOOK_DETAIL_CAP);
    let segments = split_into_segments(command);
    let refspec = segments
        .iter()
        .find_map(|segment| find_push_refspec(segment))??;
    let branch = destination_branch(&refspec.value)?;
    let ends_on_refspec = !command.ends_with(js::is_space) && command.ends_with(&refspec.raw);
    (!(possibly_truncated && ends_on_refspec)).then_some(branch)
}

/// `None` for a command that is no push, and `Some(None)` for a push that names no single branch.
fn find_push_refspec(segment: &[CommandToken]) -> Option<Option<&CommandToken>> {
    let value = |index: usize| segment.get(index).map(|token| token.value.as_str());
    let mut index = usize::from(value(0) == Some("&"));
    if !is_git_executable(value(index)?) {
        return None;
    }
    index += 1;
    while let Some(option) = value(index).filter(|word| word.starts_with('-')) {
        index += if GIT_GLOBAL_VALUE_OPTIONS.contains(&option) {
            2
        } else {
            1
        };
    }
    if value(index) != Some("push") {
        return None;
    }
    index += 1;
    let mut has_remote = false;
    let mut options_ended = false;
    while let Some(word) = value(index) {
        if !options_ended && word.starts_with('-') {
            if NO_SINGLE_BRANCH_OPTIONS.contains(&word) {
                return Some(None);
            }
            options_ended = word == "--";
            index += if VALUE_OPTIONS.contains(&word) { 2 } else { 1 };
        } else if word == "&>" || REDIRECT.is_match(word) {
            index += if word == "&>" || BARE_REDIRECT.is_match(word) {
                2
            } else {
                1
            };
        } else if word == "&" {
            index += 1;
        } else if has_remote {
            return Some(segment.get(index));
        } else {
            has_remote = true;
            index += 1;
        }
    }
    Some(None)
}

fn destination_branch(refspec: &str) -> Option<String> {
    let without_force = refspec.strip_prefix('+').unwrap_or(refspec);
    let target = match without_force.split_once(':') {
        Some(("", _)) => return None,
        Some((_, destination)) => destination,
        None => {
            let source = without_force;
            if matches!(source, "HEAD" | "@") || source.starts_with("@{") {
                return None;
            }
            if source.contains(['~', '^']) || HEX_ID.is_match(source) {
                return None;
            }
            source
        }
    };
    let target = match target.strip_prefix("refs/heads/") {
        Some(branch) => branch,
        None if target.starts_with("refs/") => return None,
        None => target,
    };
    (target != "HEAD" && is_safe_branch_name(target)).then(|| target.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn finds_the_pushed_branch() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "pushed-branch") {
            case.assert_returns(&parse_pushed_branch(&case.argument::<String>(0), None));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "pushed-branch-told") {
            let command: String = case.argument(0);
            case.assert_returns(&parse_pushed_branch(&command, Some(case.argument(1))));
        }
    }

    #[test]
    fn knows_a_safe_branch_name() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "safe-branch-name") {
            case.assert_returns(&is_safe_branch_name(&case.argument::<String>(0)));
        }
    }
}

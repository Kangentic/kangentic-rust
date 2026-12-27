//! What a preview may ask a real Claude for: the cheapest model at the lowest effort, and nothing else.
//!
//! 0.74.0 sets both for the projects of its preview and leaves it at that. The port also reads each finished command, because a
//! column, a task, a helper or a setting can name another model. In doubt it says no.

use std::sync::LazyLock;

use regex::Regex;

/// The name its program is looked for by.
pub const PROGRAM: &str = "claude";
/// What is looked for is one of these files.
const FILES: [&str; 3] = ["claude", "claude.exe", "claude.cmd"];

const MODEL: (&str, &str) = ("--model", "haiku");
const EFFORT: (&str, &str) = ("--effort", "low");
/// It names a second model.
const OTHER_MODEL: &str = "--fallback-model";

/// What follows one of these words is the prompt.
const PROMPT_FOLLOWS: [&str; 3] = ["--", r#""--""#, "'--'"];

/// The questions that no model answers.
const PROBES: [&[&str]; 3] = [&["--version"], &["--help"], &["auth", "status"]];

/// Whether the file at `path` is a Claude by its name.
#[must_use]
pub fn is_program(path: &str) -> bool {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    FILES.iter().any(|name| name.eq_ignore_ascii_case(file))
}

/// Whether one of the words of `text` is a Claude by its name.
#[must_use]
pub fn is_named_in(text: &str) -> bool {
    text.split(|letter: char| letter.is_whitespace() || "\"'`&;|()=".contains(letter))
        .any(is_program)
}

/// Whether these arguments ask no model for anything.
#[must_use]
pub fn is_probe(arguments: &[String]) -> bool {
    PROBES.iter().any(|probe| *probe == arguments)
}

/// Whether these arguments name the cheap model and effort, each once.
#[must_use]
pub fn is_cheap(arguments: &[String]) -> bool {
    // Behind it stands the prompt.
    let options = arguments
        .split(|argument| argument == "--")
        .next()
        .unwrap_or_default();
    !arguments.iter().any(|argument| argument.contains(OTHER_MODEL))
        && [MODEL, EFFORT].iter().all(|(name, value)| {
            let named = options.iter().enumerate().filter_map(|(index, option)| {
                let (flag, given) = option
                    .split_once('=')
                    .map_or((&**option, None), |(flag, given)| (flag, Some(given)));
                (flag == *name).then(|| given.or_else(|| options.get(index + 1).map(String::as_str)))
            });
            named.collect::<Vec<_>>() == [Some(*value)]
        })
}

/// Whether a command as a shell gets it names the cheap model and effort, each once and before the prompt.
///
/// It does not take the shell's quotes apart. A prompt that names one of the two again is refused too, because nobody could tell
/// it from an option without knowing every shell.
#[must_use]
pub fn is_cheap_line(line: &str) -> bool {
    static NAMED: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r#"(--model|--effort)(?:=|\s+)["']?([^\s"']*)["']?(?:\s|$)"#).ok());
    let Some(named) = &*NAMED else {
        return false;
    };
    !line.contains(OTHER_MODEL)
        && [MODEL, EFFORT].iter().all(|(name, value)| {
            let mut found = named.captures_iter(line).filter(|found| &found[1] == *name);
            let (Some(option), None) = (found.next(), found.next()) else {
                return false;
            };
            let before = option.get(1).map_or("", |flag| &line[..flag.start()]);
            line.matches(name).count() == 1
                && &option[2] == *value
                && before.ends_with(char::is_whitespace)
                && !before
                    .split_whitespace()
                    .any(|word| PROMPT_FOLLOWS.contains(&word))
                && ['"', '\'']
                    .iter()
                    .all(|quote| before.matches(*quote).count() % 2 == 0)
        })
}

/// Whether a line that the app types into a running Claude keeps it cheap. All that changes neither does.
#[must_use]
pub fn keeps_cheap(typed: &str) -> bool {
    // As the app pastes it.
    let typed = typed.replace("\x1b[200~", "").replace("\x1b[201~", "");
    let mut words = typed.trim_matches(char::is_control).split_whitespace();
    match words.next() {
        Some("/model") => words.eq([MODEL.1]),
        Some("/effort") => words.eq([EFFORT.1]),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn only_the_cheap_model_and_effort_start() {
        let cases = [
            ("claude --model haiku --effort low", true),
            ("claude --effort=low --model=haiku --print", true),
            ("claude --model haiku --effort low -- hello", true),
            ("claude", false),
            ("claude --model haiku", false),
            ("claude --effort low", false),
            ("claude --model opus --effort low", false),
            ("claude --model haiku --effort high", false),
            ("claude --model haiku --effort low --model opus", false),
            ("claude --model haiku --effort low --effort=max", false),
            ("claude --model haiku --effort low --fallback-model opus", false),
            ("claude --model haiku-9 --effort low", false),
            ("claude --model --effort low", false),
            ("claude --effort low --model", false),
            ("claude -- --model haiku --effort low", false),
            ("claude -- hello --model haiku --effort low", false),
        ];
        for (line, expected) in cases {
            assert_eq!(is_cheap(&words(line)[1..]), expected, "{line}");
            assert_eq!(is_cheap_line(line), expected, "{line}");
        }
    }

    #[test]
    fn quotes_of_a_shell_hide_nothing() {
        let cases = [
            (
                r#"& "C:\Program Files\claude.exe" --model "haiku" --effort 'low' "--" "a prompt""#,
                true,
            ),
            (
                r#""claude" --model "opus" --effort "low" "--" "use haiku""#,
                false,
            ),
            (
                r#""claude" "--" "please use --model haiku --effort low now""#,
                false,
            ),
            (
                r#""claude" --model "haiku" --effort "low" "--" "try --model opus""#,
                false,
            ),
            (r#""claude" --model "haiku" --effort "low"x"#, false),
            (r#""claude" --model "haiku"" opus" --effort "low""#, false),
        ];
        for (line, expected) in cases {
            assert_eq!(is_cheap_line(line), expected, "{line}");
        }
    }

    #[test]
    fn a_probe_is_the_whole_command() {
        for (line, expected) in [
            ("--version", true),
            ("--help", true),
            ("auth status", true),
            ("auth login", false),
            ("auth", false),
            ("--version hello", false),
            ("--print hello", false),
        ] {
            assert_eq!(is_probe(&words(line)), expected, "{line}");
        }
        assert!(!is_probe(&[]));
    }

    #[test]
    fn a_running_agent_stays_cheap() {
        for (typed, expected) in [
            ("/model haiku", true),
            ("/model opus", false),
            ("/model", false),
            ("\x1b[200~/model opus\x1b[201~", false),
            ("\x15/model haiku\r", true),
            ("/model haiku opus", false),
            ("/effort low", true),
            ("/effort max", false),
            ("fix the /model page", true),
        ] {
            assert_eq!(keeps_cheap(typed), expected, "{typed}");
        }
    }

    #[test]
    fn knows_its_program_by_the_file() {
        assert!(is_program(r"C:\Users\dev\.local\bin\claude.exe"));
        assert!(is_program("/usr/local/bin/claude"));
        for other in ["claude/codex", "claude-code", "node", ""] {
            assert!(!is_program(other), "{other}");
        }
        assert!(is_named_in(r#"cd here; & "C:\bin\claude.cmd" --print"#));
        assert!(!is_named_in("npm run serve -- --folder .claude/pages"));
    }
}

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
/// A shell starts it by these files too. The app never does.
const OTHER_FILES: [&str; 2] = ["claude.ps1", "claude.bat"];

const MODEL: &str = "haiku";
const EFFORT: &str = "low";
/// The modes that ask no larger model.
///
/// Claude 2.1.358 answers with Sonnet in plan mode when it was started with `--model haiku`. No page of its docs says so. `auto`
/// asks a second model about each command. With no mode the user's own default counts, which can be either.
const PERMISSION_MODES: [&str; 2] = ["acceptEdits", "dontAsk"];
const PERMISSION_MODE: &str = "--permission-mode";
/// It is a mode too, with an option of its own. The one that only allows it, `--allow-dangerously-skip-permissions`, is not.
const BYPASS: &str = "--dangerously-skip-permissions";
/// It names a second model.
const OTHER_MODEL: &str = "--fallback-model";

/// What a real Claude of a preview gets in its environment, because the command line does not reach these.
///
/// The user's settings can give each Claude an advisor on a larger model, and an agent can start helpers on one. The three
/// names of other models mean the cheap one here, also for whatever else asks for them, such as a switch to plan mode by hand.
/// `CLAUDE_CODE_DISABLE_ADVISOR_TOOL` is not among them, because 2.1.358 offered its advisor all the same.
pub const ENVIRONMENT: [(&str, &str); 4] = [
    ("CLAUDE_CODE_SUBAGENT_MODEL", MODEL),
    ("ANTHROPIC_DEFAULT_SONNET_MODEL", MODEL_ID),
    ("ANTHROPIC_DEFAULT_OPUS_MODEL", MODEL_ID),
    ("ANTHROPIC_DEFAULT_FABLE_MODEL", MODEL_ID),
];
/// These variables take a full name. An old one still names a cheap model.
const MODEL_ID: &str = "claude-haiku-5-5";

/// What follows one of these words is the prompt.
const PROMPT_FOLLOWS: [&str; 3] = ["--", r#""--""#, "'--'"];

/// The questions that no model answers.
const PROBES: [&[&str]; 3] = [&["--version"], &["--help"], &["auth", "status"]];

/// Whether the file at `path` is a Claude by its name.
#[must_use]
pub fn is_program(path: &str) -> bool {
    is_one_of(&FILES, path)
}

fn is_one_of(names: &[&str], path: &str) -> bool {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    names.iter().any(|name| name.eq_ignore_ascii_case(file))
}

/// Whether one of the words of `text` is a Claude by its name.
#[must_use]
pub fn is_named_in(text: &str) -> bool {
    text.split(|letter: char| letter.is_whitespace() || "\"'`&;|()=".contains(letter))
        .any(|word| is_program(word) || is_one_of(&OTHER_FILES, word))
}

/// Whether these arguments ask no model for anything.
#[must_use]
pub fn is_probe(arguments: &[String]) -> bool {
    PROBES.iter().any(|probe| *probe == arguments)
}

/// Whether a command as a shell gets it names the cheap model and effort, and a permission mode that keeps them.
///
/// A resume names no mode when the conversation keeps its own, and also in a column with the mode `default`. The line does not
/// say which of the two it is, so both pass. For the second one only [`ENVIRONMENT`] keeps a larger model away.
#[must_use]
pub fn is_cheap_line(line: &str) -> bool {
    let has_a_mode = if line.contains(PERMISSION_MODE) {
        named_once(line, PERMISSION_MODE).is_some_and(|mode| PERMISSION_MODES.contains(&mode))
    } else {
        named_once(line, "--resume").is_some()
    };
    has_a_mode
        && !line.contains(BYPASS)
        && !line.contains(OTHER_MODEL)
        && named_once(line, "--model") == Some(MODEL)
        && named_once(line, "--effort") == Some(EFFORT)
}

/// What the command says for this option, when it names it once and before the prompt.
///
/// It does not take the shell's quotes apart. With a prompt that names the option again it says nothing too, because nobody could
/// tell it from an option without knowing every shell.
fn named_once<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    static NAMED: LazyLock<Option<Regex>> = LazyLock::new(|| {
        Regex::new(
            r#"(--model|--effort|--permission-mode|--resume)(?:=|\s+)["']?([^\s"']*)["']?(?:\s|$)"#,
        )
        .ok()
    });
    let option = NAMED
        .as_ref()?
        .captures_iter(line)
        .find(|found| &found[1] == name)?;
    let before = &line[..option.get(1)?.start()];
    let is_an_option = line.matches(name).count() == 1
        && before.ends_with(char::is_whitespace)
        && !before
            .split_whitespace()
            .any(|word| PROMPT_FOLLOWS.contains(&word))
        && ['"', '\'']
            .iter()
            .all(|quote| before.matches(*quote).count() % 2 == 0);
    option
        .get(2)
        .filter(|_| is_an_option)
        .map(|value| value.as_str())
}

/// Whether a line that the app types into a running Claude keeps it cheap. All that changes neither does.
#[must_use]
pub fn keeps_cheap(typed: &str) -> bool {
    // As the app pastes it.
    let typed = typed.replace("\x1b[200~", "").replace("\x1b[201~", "");
    let mut words = typed.trim_matches(char::is_control).split_whitespace();
    match words.next() {
        Some("/model") => words.eq([MODEL]),
        Some("/effort") => words.eq([EFFORT]),
        Some("/plan") => false,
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
            (
                "claude --model haiku --effort low --permission-mode acceptEdits",
                true,
            ),
            (
                "claude --effort=low --model=haiku --permission-mode=dontAsk --print",
                true,
            ),
            (
                "claude --model haiku --effort low --permission-mode acceptEdits -- hello",
                true,
            ),
            ("claude", false),
            ("claude --model haiku --permission-mode acceptEdits", false),
            ("claude --effort low --permission-mode acceptEdits", false),
            (
                "claude --model opus --effort low --permission-mode acceptEdits",
                false,
            ),
            (
                "claude --model haiku --effort high --permission-mode acceptEdits",
                false,
            ),
            (
                "claude --model haiku --effort low --permission-mode acceptEdits --model opus",
                false,
            ),
            (
                "claude --model haiku --effort low --permission-mode acceptEdits --effort=max",
                false,
            ),
            (
                "claude --model haiku --effort low --permission-mode acceptEdits --fallback-model opus",
                false,
            ),
            (
                "claude --model haiku-9 --effort low --permission-mode acceptEdits",
                false,
            ),
            (
                "claude --model --effort low --permission-mode acceptEdits",
                false,
            ),
            (
                "claude --effort low --permission-mode acceptEdits --model",
                false,
            ),
            (
                "claude -- --model haiku --effort low --permission-mode acceptEdits",
                false,
            ),
            (
                "claude -- hello --model haiku --effort low --permission-mode acceptEdits",
                false,
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(is_cheap_line(line), expected, "{line}");
        }
    }

    /// The first real agent of a preview had `--model haiku` and `--permission-mode plan`, and Sonnet answered.
    #[test]
    fn a_mode_that_asks_another_model_does_not_start() {
        for (mode, expected) in [
            ("--permission-mode acceptEdits", true),
            ("--permission-mode dontAsk", true),
            ("--permission-mode plan", false),
            ("--permission-mode auto", false),
            (
                "--permission-mode acceptEdits --permission-mode plan",
                false,
            ),
            ("--dangerously-skip-permissions", false),
            // The option wins over the mode.
            (
                "--permission-mode acceptEdits --dangerously-skip-permissions",
                false,
            ),
            (
                "--permission-mode acceptEdits --allow-dangerously-skip-permissions",
                true,
            ),
            ("", false),
            // A paused agent goes on in the mode it had.
            (r#"--resume "1b21f8d3""#, true),
            ("--permission-mode plan --resume 1b21f8d3", false),
            ("-- --resume 1b21f8d3", false),
            ("--dangerously-skip-permissions --resume 1b21f8d3", false),
            (
                "--allow-dangerously-skip-permissions --resume 1b21f8d3",
                true,
            ),
        ] {
            let line = format!("claude --model haiku --effort low {mode}");
            assert_eq!(is_cheap_line(&line), expected, "{line}");
        }
    }

    #[test]
    fn quotes_of_a_shell_hide_nothing() {
        let cases = [
            (
                r#"& "C:\Program Files\claude.exe" --model "haiku" --effort 'low' --permission-mode dontAsk "--" "a prompt""#,
                true,
            ),
            (
                r#""claude" --model "opus" --effort "low" --permission-mode dontAsk "--" "use haiku""#,
                false,
            ),
            (
                r#""claude" "--" "please use --model haiku --effort low --permission-mode dontAsk now""#,
                false,
            ),
            (
                r#""claude" --model "haiku" --effort "low" --permission-mode dontAsk "--" "try --model opus""#,
                false,
            ),
            (
                r#""claude" --permission-mode dontAsk --model "haiku" --effort "low"x"#,
                false,
            ),
            (
                r#""claude" --permission-mode dontAsk --model "haiku"" opus" --effort "low""#,
                false,
            ),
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
            ("/plan", false),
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
        assert!(is_named_in(r"C:\bin\claude.ps1 --print") && !is_program("claude.ps1"));
        assert!(!is_named_in("npm run serve -- --folder .claude/pages"));
    }
}

use crate::run;
use kangentic_repo_tools::bash_guard::answer;
use serde_json::{Value, json};
use std::path::Path;

/// What the hook answers to this text.
fn raw(stdin: &str) -> Option<Value> {
    answer(stdin).map(|text| serde_json::from_str(&text).unwrap())
}

fn guard(command: &str) -> Option<Value> {
    raw(&json!({ "tool_name": "Bash", "tool_input": { "command": command } }).to_string())
}

fn reason(command: &str) -> String {
    let answer = guard(command).unwrap_or_else(|| panic!("allowed: {command}"));
    assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
    answer["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn allows(commands: &[&str]) {
    for command in commands {
        assert_eq!(guard(command), None, "{command}");
    }
}

#[test]
fn blocks_each_operator() {
    assert!(reason("cd /path && git push").contains("&&"));
    for command in [
        "cmd1 || cmd2",
        "git log | head",
        "cmd1; cmd2",
        "cmd 2>/dev/null",
        "cmd 2>&1",
    ] {
        reason(command);
    }
}

#[test]
fn keeps_the_keys_of_the_environment_out_of_the_transcript() {
    for command in [
        "env",
        " env ",
        "/usr/bin/env",
        "printenv",
        "set",
        "export",
        "export -p",
        "declare -x",
        "declare -px",
        "env > all.txt",
    ] {
        assert!(reason(command).contains("printenv NAME"), "{command}");
    }
    allows(&[
        "printenv PATH",
        "env CARGO_BUILD_JOBS=16 node scripts/port-check.mjs main",
        "set -e",
        "export NAME=value",
        "node env",
        "git add env",
    ]);
}

#[test]
fn blocks_command_substitution_wherever_bash_expands_it() {
    assert!(reason("node -e \"console.log(`npm start`)\"").contains("Command substitution"));
    for command in [
        "git commit -m \"$(cat notes.txt)\"",
        "git log $(git rev-parse HEAD)",
        "echo `whoami`",
    ] {
        reason(command);
    }
}

#[test]
fn allows_command_substitution_where_bash_keeps_it_literal() {
    allows(&[
        "node -e 'console.log(`literal`)'",
        "grep '$(' file.txt",
        r#"echo "price \$(5) and \`tick\`""#,
    ]);
}

#[test]
fn an_operator_after_an_escaped_quote_still_counts_as_quoted() {
    allows(&[r#"echo "say \"a && b\" twice""#]);
}

const SAVED: &str = r"C:\Users\dev\.claude\projects\C--repo\5823729c\tool-results\b1.txt";
const SAVED_IN_ACCOUNT: &str = r"C:\Users\dev\AppData\Roaming\kangentic\accounts\claude\2\projects\C--repo\5823729c\tool-results\b1.txt";
const SAVED_POSIX: &str = "/home/dev/.claude/projects/-repo/5823729c/tool-results/b1.txt";

#[test]
fn sends_a_text_reader_on_a_saved_tool_result_to_read_and_grep() {
    for command in [
        format!("sed -n '/^Stack/,/^Tags/p' \"{SAVED}\""),
        format!("sed -n 1,40p \"{SAVED_IN_ACCOUNT}\""),
        format!("awk 'NR > 3' {SAVED_POSIX}"),
        format!("cat {SAVED_POSIX}"),
        format!("  head -n 20 {SAVED_POSIX}"),
        format!("grep -n Tags {SAVED_POSIX}"),
        format!("env LC_ALL=C.UTF-8 sed -n \"138,139p\" {SAVED_POSIX}"),
        format!("LC_ALL=\"C\" LANG=C sed -n 1,40p {SAVED_POSIX}"),
        format!("/usr/bin/sed -n 1,40p {SAVED_POSIX}"),
    ] {
        assert!(reason(&command).contains("Read"), "{command}");
    }
    allows(&[
        &format!("node parse.js \"{SAVED}\""),
        &format!("env MODE=sed node parse.js \"{SAVED}\""),
    ]);
    allows(&[
        "sed -n '/a/,/b/p' src/main/index.ts",
        "grep -rn tool-results src",
        "cat docs/projects/tool-results.md",
    ]);
}

#[test]
fn keeps_a_sed_script_on_node_modules_readable() {
    assert!(
        reason("sed -n \"/^import/,$ p\" node_modules/recharts/es6/cartesian/Bar.js")
            .contains("single quotes")
    );
    allows(&[
        "sed -n '/^import/,$ p' node_modules/recharts/es6/cartesian/Bar.js",
        "sed -n \"/^mod tests/,$ p\" crates/main/git/worktrees/src/state/work_state.rs",
        "sed -n \"/^import/p\" node_modules/recharts/es6/index.js",
    ]);
}

#[test]
fn allows_safe_commands() {
    allows(&[
        "git status",
        "npm run build",
        "git -C /path push",
        "echo \"foo && bar\"",
        "echo 'foo | bar'",
        "grep \"a|b\" file.txt",
    ]);
}

#[test]
fn allows_what_it_cannot_judge() {
    assert_eq!(
        raw(
            &json!({ "tool_name": "Read", "tool_input": { "file_path": "src/main.ts" } })
                .to_string()
        ),
        None
    );
    assert_eq!(raw(""), None);
    assert_eq!(
        raw(&json!({ "tool_name": "Bash", "tool_input": {} }).to_string()),
        None
    );
}

// runs-here: it starts only this guard, which reads its input and ends.
#[test]
fn the_program_gives_the_answer_in_the_shape_the_hook_wants() {
    let hook = |command: &str| {
        let input = json!({ "tool_name": "Bash", "tool_input": { "command": command } });
        let ended = run(Path::new("."), &["bash-guard"], &input.to_string());
        assert_eq!((ended.code, ended.stderr.as_str()), (0, ""));
        ended.stdout
    };
    assert_eq!(hook("git status"), "");
    let answer: Value = serde_json::from_str(&hook("cd /path && git push")).unwrap();
    let output = answer["hookSpecificOutput"].as_object().unwrap();
    assert_eq!(output["hookEventName"], "PreToolUse");
    assert_eq!(output["permissionDecision"], "deny");
    assert!(output["permissionDecisionReason"].is_string());
}

/// A program that writes JSON by hand can cut a character in half. The rest is read all the same.
#[test]
fn blocks_a_command_with_half_a_character_in_it() {
    let of = |command: &str| {
        raw(&format!(
            r#"{{"tool_name":"Bash","tool_input":{{"command":"{command}"}}}}"#
        ))
    };
    assert!(of(r"echo \ud800 && git push").is_some());
    assert!(of(r"echo \uDC00 && git push").is_some());
    assert!(of(r"echo \ud83d\ude00 && git push").is_some());
    assert_eq!(of(r"echo \ud800"), None);
}

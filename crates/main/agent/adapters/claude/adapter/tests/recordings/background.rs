//! Runs of the Claude CLI, and the stop of a session in the background. Not recorded, because the original starts
//! programs. The cases are those of `claude-cli-run.test.ts`, `claude-cli-run-account-env.test.ts`,
//! `claude-background-sessions.test.ts` and `claude-background-stop-account-env.test.ts`.

use std::sync::Mutex;
use std::time::Duration;

use kangentic_agent_claude::claude::background::background_sessions::StopBackgroundSession;
use kangentic_agent_claude::claude::launch::cli_run::{ClaudeCli, ClaudeCliError};
use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::utility_process::off_main_exec::{ExecFailure, ExecFailureKind};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::claude_cli::claude_cli;
use crate::outside::{Answer, Runs, Warnings, line_of};

const TIMEOUT: Duration = Duration::from_millis(7_500);
const WINDOWS_CLI: &str = r"C:\Users\dev\Program Files\Claude Code\claude.cmd";
const DISTRO_CLI: &str = r"\\wsl.localhost\Ubuntu\home\dev\.local\bin\claude";
const CLI: &str = "/usr/bin/claude";

fn environment(variables: &[(&str, &str)]) -> Environment {
    variables
        .iter()
        .map(|&(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn echoing(platform: Platform) -> (ClaudeCli, Runs) {
    claude_cli(platform, environment(&[("LANG", "C")]), |_| {
        Answer::prints("done")
    })
}

#[tokio::test]
async fn takes_plain_arguments_only() {
    for platform in [Platform::Windows, Platform::Linux] {
        let (cli, runs) = echoing(platform);
        for refused in ["a & b", "x;y", "", "a|b", "$(whoami)", "/etc/x", "/", "a\n"] {
            let ran = cli
                .run(CLI, &["agents", "--json", refused], TIMEOUT, None)
                .await;
            assert!(matches!(ran, Err(ClaudeCliError::NotPlain)), "{refused:?}");
        }
        assert_eq!(runs.lines(), [""; 0]);
        let taken = ["--flag=value", "Id_1.2:3-4", "/usage"];
        assert_eq!(cli.run(CLI, &taken, TIMEOUT, None).await.unwrap(), "done");
    }
}

#[tokio::test]
async fn runs_a_line_on_windows_and_a_file_elsewhere() {
    let stop = ["stop", "8c4cb30b"];
    let (cli, runs) = echoing(Platform::Windows);
    cli.run(WINDOWS_CLI, &stop, TIMEOUT, None).await.unwrap();
    cli.run(r"C:\%APPDATA%\claude.cmd", &stop, TIMEOUT, None)
        .await
        .unwrap();
    let lines = runs.lines();
    assert_eq!(lines[0], format!("\"{WINDOWS_CLI}\" stop 8c4cb30b"));
    // The shell must not put a variable in place of the folder.
    assert!(!lines[1].contains("%APPDATA%"), "{}", lines[1]);
    for platform in [Platform::Linux, Platform::MacOs] {
        let (cli, others) = echoing(platform);
        cli.run(CLI, &stop, TIMEOUT, None).await.unwrap();
        assert_eq!(others.lines(), [r#"/usr/bin/claude ["stop", "8c4cb30b"]"#]);
        assert!(!others.all()[0].options.windows_hide);
    }
    let options = &runs.all()[0].options;
    assert!(options.windows_hide);
    assert_eq!(options.timeout, Some(TIMEOUT));
    assert_eq!(options.max_buffer, Some(4 * 1024 * 1024));
}

#[tokio::test]
async fn an_account_brings_its_home() {
    let account = environment(&[("CLAUDE_CONFIG_DIR", "/accounts/two")]);
    for platform in [Platform::Windows, Platform::Linux] {
        let (cli, runs) = echoing(platform);
        cli.run(CLI, &["auth", "status"], TIMEOUT, Some(&account))
            .await
            .unwrap();
        let env = runs.all().remove(0).options.env.unwrap();
        assert_eq!(env["CLAUDE_CONFIG_DIR"], "/accounts/two");
        assert_eq!(env["LANG"], "C");
    }
}

#[tokio::test]
async fn a_cli_in_a_distro_runs_there() {
    let (cli, runs) = echoing(Platform::Windows);
    let account = environment(&[("CLAUDE_CONFIG_DIR", "/accounts/two")]);
    let list = ["agents", "--json"];
    let refused = cli.run(DISTRO_CLI, &list, TIMEOUT, Some(&account)).await;
    assert!(matches!(refused, Err(ClaudeCliError::AccountHomeInWsl)));
    assert_eq!(runs.lines(), [""; 0]);
    let none = Environment::default();
    let ran = cli.run(DISTRO_CLI, &list, TIMEOUT, Some(&none)).await;
    assert_eq!(ran.unwrap(), "done");
    let line = runs.lines().remove(0);
    assert!(line.contains("wsl") && line.contains("Ubuntu"), "{line}");
    assert!(line.contains("/home/dev/.local/bin/claude"), "{line}");
    let options = &runs.all()[0].options;
    assert_eq!(options.timeout, Some(TIMEOUT));
    assert_eq!(options.max_buffer, Some(4 * 1024 * 1024));
}

#[tokio::test]
async fn a_run_that_fails_says_why() {
    let (cli, _) = claude_cli(Platform::Linux, Environment::default(), |_| {
        Answer::fails("exit 2")
    });
    let failed = cli.run(CLI, &["agents"], TIMEOUT, None).await.unwrap_err();
    assert_eq!(failed.to_string(), "exit 2");
}

/// `claude auth status` ends with 1 when nobody is signed in, and says so in what it prints.
#[tokio::test]
async fn a_run_that_fails_in_a_distro_keeps_what_it_printed() {
    for (killed, printed) in [(false, "signed out"), (true, "")] {
        let failure = ExecFailure {
            message: "Command failed".to_owned(),
            code: None,
            exit_code: (!killed).then_some(1),
            killed,
            signal: None,
            stdout: "signed out".to_owned(),
            stderr: String::new(),
            cmd: None,
        };
        let (cli, _) = claude_cli(Platform::Windows, Environment::default(), move |_| {
            Answer::ends(failure.clone())
        });
        let failed = cli
            .run(DISTRO_CLI, &["auth", "status"], TIMEOUT, None)
            .await;
        let failed = failed.unwrap_err();
        assert_eq!(failed.printed(), printed);
        let kind = if killed {
            ExecFailureKind::Timeout
        } else {
            ExecFailureKind::ExitCode
        };
        assert_eq!(failed.run_failure().kind, kind);
    }
}

const MOVED: &str = "8c4cb30b-352c-4d33-ba24-3c53324bfd49";
const LIST: &str = r#"/usr/bin/claude ["agents", "--json"]"#;
const STOP: &str = r#"/usr/bin/claude ["stop", "8c4cb30b"]"#;

/// A session as Claude lists it. Only a live one has a `pid`.
fn session(id: &str, conversation: &str, is_alive: bool) -> Value {
    let mut session = json!({ "id": id, "kind": "background", "sessionId": conversation });
    if is_alive {
        session["pid"] = json!(101);
    }
    session
}

fn listing(sessions: &[Value]) -> Answer {
    Answer::prints(json!(sessions).to_string())
}

fn alive() -> Answer {
    listing(&[session("8c4cb30b", MOVED, true)])
}

fn gone() -> Answer {
    listing(&[session("8c4cb30b", MOVED, false)])
}

fn stopped() -> Answer {
    Answer::prints("stopped\n")
}

/// What one stop did.
struct Stopped {
    answer: bool,
    lines: Vec<String>,
    warnings: Vec<String>,
    took: Duration,
    last_timeout: Duration,
}

async fn stop_with(
    conversation: &str,
    answer: impl Fn(&str) -> Answer + Send + Sync + 'static,
) -> Stopped {
    let warnings = Warnings::listen();
    let (cli, runs) = claude_cli(Platform::Linux, Environment::default(), move |request| {
        answer(&line_of(request))
    });
    let started_at = Instant::now();
    let stop = StopBackgroundSession {
        agent_session_id: conversation,
        cli_path: CLI,
        env: None,
    };
    let answer = stop.stop(&cli).await;
    let last = runs.all().pop().unwrap();
    Stopped {
        answer,
        lines: runs.lines(),
        warnings: warnings.all(),
        took: started_at.elapsed(),
        last_timeout: last.options.timeout.unwrap(),
    }
}

/// A stop whose runs end like this, one after the other.
async fn stop_through(conversation: &str, answers: Vec<Answer>) -> Stopped {
    let answers = Mutex::new(answers.into_iter());
    let next = move |_: &str| answers.lock().unwrap().next().unwrap();
    stop_with(conversation, next).await
}

#[tokio::test(start_paused = true)]
async fn stops_the_session_that_holds_the_conversation() {
    let done = stop_through(MOVED, vec![alive(), stopped(), gone()]).await;
    assert!(done.answer);
    assert_eq!(done.lines, [LIST, STOP, LIST]);
    assert_eq!(done.warnings, [""; 0]);
    let several = [
        session("--all", MOVED, true),
        session("aaaa1111", MOVED, true),
        session("bbbb2222", MOVED, true),
        session("cccc3333", "another", true),
    ];
    let after = [session("aaaa1111", MOVED, false), several[3].clone()];
    let answers = vec![listing(&several), stopped(), stopped(), listing(&after)];
    let done = stop_through(MOVED, answers).await;
    assert!(done.answer);
    let of = |id: &str| STOP.replace("8c4cb30b", id);
    assert_eq!(done.lines, [LIST, &of("aaaa1111"), &of("bbbb2222"), LIST]);
}

/// Claude cuts the name of a session, which can go through an emoji.
#[tokio::test(start_paused = true)]
async fn stops_a_session_beside_one_with_a_cut_name() {
    let listed = alive().result.unwrap();
    let cut = listed.replacen(
        '[',
        r#"[{"id":"aaaa1111","kind":"background","name":"Fix \ud83d"},"#,
        1,
    );
    let done = stop_through(MOVED, vec![Answer::prints(cut), stopped(), gone()]).await;
    assert!(done.answer);
    assert_eq!(done.lines, [LIST, STOP, LIST]);
}

#[tokio::test(start_paused = true)]
async fn stops_nothing_else() {
    let mut interactive = session("8c4cb30b", MOVED, true);
    interactive["kind"] = json!("interactive");
    let others = [
        interactive,
        session("0005843e", "another", true),
        session("8c4cb30b", MOVED, false),
        session("8c4cb30b & calc", MOVED, true),
        session("-h", MOVED, true),
        session("--all", MOVED, true),
        session("", MOVED, true),
        json!({ "pid": 1, "kind": "background", "sessionId": MOVED }),
        json!({ "pid": "101", "id": "8c4cb30b", "kind": "background", "sessionId": MOVED }),
        json!(null),
    ];
    let done = stop_through(MOVED, vec![listing(&others)]).await;
    assert!(!done.answer);
    assert_eq!(done.lines, [LIST]);
    assert_eq!(done.warnings, [""; 0]);
}

/// The listing that Claude Code 2.1.316 printed.
#[tokio::test(start_paused = true)]
async fn reads_what_claude_really_prints() {
    const CAPTURED: &str = include_str!(
        "../../../../../../../../tests/fixtures/claude-background-move/agents-list.json"
    );
    const LIVE: &str = "59769594-7995-49c4-9410-5a1b408802b9";
    for other in [
        "c32d75aa-9c51-4693-85d6-7b36c4a5658a",
        "a5d43424-eaa8-4b41-b6e3-f4b758bc4de8",
    ] {
        let done = stop_through(other, vec![Answer::prints(CAPTURED)]).await;
        assert!(!done.answer);
    }
    let mut after: Vec<Value> = serde_json::from_str(CAPTURED).unwrap();
    for entry in &mut after {
        entry.as_object_mut().unwrap().remove("pid");
    }
    let done = stop_through(
        LIVE,
        vec![Answer::prints(CAPTURED), stopped(), listing(&after)],
    )
    .await;
    assert!(done.answer);
    assert_eq!(done.lines[1], STOP.replace("8c4cb30b", "59769594"));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_fails_counts_by_whether_a_stop_ran() {
    let bad = || {
        [
            Answer::fails("spawn ENOENT\nmore"),
            Answer::prints("not json"),
            Answer::prints(r#"{"sessions":[]}"#),
        ]
    };
    for listing in bad() {
        let done = stop_through(MOVED, vec![listing]).await;
        assert!(!done.answer);
        assert_eq!(done.warnings.len(), 1);
        assert!(
            done.warnings[0]
                .starts_with("[claude] could not stop a background session for 8c4cb30b: ")
        );
        assert!(!done.warnings[0].contains("more"));
    }
    for listing in bad() {
        let done = stop_through(MOVED, vec![alive(), stopped(), listing]).await;
        assert!(done.answer);
        assert_eq!(done.warnings.len(), 1);
        assert!(done.warnings[0].contains("but could not confirm it ended"));
    }
    let done = stop_through(MOVED, vec![alive(), Answer::fails("no")]).await;
    assert!(!done.answer);
    let two = listing(&[
        session("aaaa1111", MOVED, true),
        session("bbbb2222", MOVED, true),
    ]);
    let done = stop_through(MOVED, vec![two, stopped(), Answer::fails("no")]).await;
    assert!(done.answer);
}

#[tokio::test(start_paused = true)]
async fn asks_again_until_the_session_is_gone() {
    let answers = vec![alive(), stopped(), alive(), alive(), gone()];
    let done = stop_through(MOVED, answers).await;
    assert!(done.answer);
    assert_eq!(done.lines.len(), 5);
    assert_eq!(done.took, Duration::from_millis(500));
    assert_eq!(done.warnings, [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn gives_a_stop_ten_seconds_in_all() {
    let no_end = "[claude] no listing showed the background session for 8c4cb30b gone within the stop's 10000 ms";
    let done = stop_with(MOVED, |line| if line == STOP { stopped() } else { alive() }).await;
    assert!(done.answer);
    assert_eq!(done.took, Duration::from_secs(10));
    assert_eq!(done.warnings, [no_end]);
    assert_eq!(done.lines.iter().filter(|line| *line == STOP).count(), 1);
    assert!((1..=250).contains(&done.last_timeout.as_millis()));
    // A stop that takes all of it leaves no time to look.
    let slow = stopped().after(Duration::from_secs(10));
    let done = stop_through(MOVED, vec![alive(), slow]).await;
    assert!(done.answer);
    assert_eq!(done.lines, [LIST, STOP]);
    assert_eq!(done.warnings, [no_end]);
}

#[tokio::test(start_paused = true)]
async fn looks_in_the_home_of_the_account() {
    let account = environment(&[("CLAUDE_CONFIG_DIR", "/accounts/two")]);
    let answers = Mutex::new(vec![alive(), stopped(), gone()].into_iter());
    let (cli, runs) = claude_cli(Platform::Linux, Environment::default(), move |_| {
        answers.lock().unwrap().next().unwrap()
    });
    let stop = StopBackgroundSession {
        agent_session_id: MOVED,
        cli_path: CLI,
        env: Some(&account),
    };
    assert!(stop.stop(&cli).await);
    for run in runs.all() {
        assert_eq!(
            run.options.env.unwrap()["CLAUDE_CONFIG_DIR"],
            "/accounts/two"
        );
    }
}

/// What never ran has no kind of run to report.
#[test]
fn a_run_that_was_refused_before_it_started_is_of_no_kind() {
    let failed = ClaudeCliError::NotPlain.run_failure();
    assert_eq!(failed.kind, ExecFailureKind::Other);
}

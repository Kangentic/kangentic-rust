//! Running a program on the host. The answers come from the original's own test, played against a fake shell,
//! because the recorder refuses to start programs.

use crate::support;

use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::host_command::{
    HostCommandOptions, plan_host_command, read_bracketed_output, run_host_command,
};
use kangentic_remote_link::helper::host_files::HostFiles;
use kangentic_remote_link::process::{ProgramEvent, ProgramExit, StopMode};
use kangentic_remote_link::protocol::messages::{HostCommandRequest, HostCommandResult};
use serde_json::{Value, json};
use support::MemoryFiles;
use support::programs::{FakePrograms, Played, settle};
use tokio::task::JoinHandle;
use tokio::time::sleep;

#[test]
fn plans_the_same_shell() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "plan-host-command") {
        let request: Value = case.argument(1);
        let args: Vec<String> = serde_json::from_value(request["args"].clone()).unwrap();
        let file = request["file"].as_str().unwrap();
        let plan = plan_host_command(&case.argument::<String>(0), file, &args);
        case.assert_returns(&json!({ "file": plan.file, "args": plan.args }));
    }
}

#[test]
fn reads_the_output_between_the_markers() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "read-bracketed-output") {
        let raw: String = case.argument(0);
        let (output, status) = read_bracketed_output(&raw);
        case.assert_returns(&json!({ "output": output, "status": status }));
    }
}

/// Run a command, and hand over the shell that was started for it.
async fn run(request: Value) -> (Played, JoinHandle<HostCommandResult>) {
    let programs = FakePrograms::default();
    let answer = spawn(programs.clone(), request);
    // The look at the folder is on another thread, and the paused clock waits for it.
    sleep(Duration::from_millis(1)).await;
    (programs.started().unwrap(), answer)
}

fn spawn(programs: FakePrograms, mut request: Value) -> JoinHandle<HostCommandResult> {
    let disk = MemoryFiles::new();
    disk.write_text("/home/dev/a", "");
    let files: Arc<dyn HostFiles> = Arc::new(disk);
    let cwd = request
        .as_object_mut()
        .unwrap()
        .remove("cwd")
        .map_or("/home/dev".to_owned(), |cwd| {
            cwd.as_str().unwrap().to_owned()
        });
    let request: HostCommandRequest = serde_json::from_value(request).unwrap();
    let options = HostCommandOptions {
        shell_path: "/bin/bash".to_owned(),
        cwd,
        base_env: IndexMap::from([
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            ("HOME".to_owned(), "/home/dev".to_owned()),
        ]),
    };
    tokio::spawn(async move { run_host_command(&request, options, &files, &programs).await })
}

async fn closes(played: &Played, code: i64) {
    played
        .does(ProgramEvent::Exited(ProgramExit::Code(code)))
        .await;
    played
        .does(ProgramEvent::Closed(ProgramExit::Code(code)))
        .await;
}

async fn answer(result: JoinHandle<HostCommandResult>) -> Value {
    serde_json::to_value(result.await.unwrap()).unwrap()
}

const APP_SERVER: &str =
    "{\"id\":1,\"method\":\"initialize\"}\n{\"id\":2,\"method\":\"hooks/list\"}\n";

fn app_server() -> Value {
    json!({ "file": "codex", "args": ["app-server"], "stdin": APP_SERVER, "stdinCloseAfterReplyId": 2, "timeoutMs": 3000 })
}

#[tokio::test(start_paused = true)]
async fn starts_the_shell_in_the_folder_with_the_merged_environment() {
    let (mut shell, result) = run(json!({
        "file": "cat", "args": ["-n"], "stdin": "{\"id\":1}\n", "env": { "EXTRA": "yes", "PATH": "/opt" }, "timeoutMs": 10_000
    }))
    .await;
    assert_eq!(shell.start.program, "/bin/bash");
    assert_eq!(shell.start.args[0], "-ilc");
    assert_eq!(shell.start.args[2..], ["cat", "-n"]);
    assert_eq!(shell.start.folder.as_deref(), Some("/home/dev"));
    assert!(shell.start.leads_group && shell.start.reads_output);
    let env: Vec<(&str, &str)> = shell
        .start
        .env
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        env,
        [("PATH", "/opt"), ("HOME", "/home/dev"), ("EXTRA", "yes")]
    );
    assert_eq!(shell.read(), ("{\"id\":1}\n".to_owned(), true));

    shell
        .prints("banner\n{\"id\":2,\"result\":\"shell startup\"}\n")
        .await;
    shell
        .prints("__KANGENTIC_BEGIN__\nout\n\n__KANGENTIC_END__ 7\n")
        .await;
    shell.complains("err\n").await;
    closes(&shell, 0).await;
    assert_eq!(
        answer(result).await,
        json!({ "code": 7, "stdout": "out\n", "stderr": "err\n", "timedOut": false })
    );
}

#[tokio::test(start_paused = true)]
async fn finds_the_opening_marker_and_the_reply_across_pieces() {
    let (mut shell, result) = run(app_server()).await;
    assert_eq!(shell.read(), (APP_SERVER.to_owned(), false));
    shell
        .prints("{\"id\":2,\"result\":\"shell startup\"}\nbanner\n__KANGENTIC_")
        .await;
    shell.prints("BEGIN__\n{\"id\":1,\"result\":{}}\n").await;
    shell
        .prints("diagnostic {\"id\":2,\"result\":{}}\n{\"id\":\"2\",\"result\":{}}\n")
        .await;
    shell
        .prints("{\"id\":2,\"method\":\"server/request\"}\n{\"id\":2,\"result\":")
        .await;
    assert!(!shell.read().1);
    shell.prints("{\"hooks\":[]}}\n").await;
    assert!(shell.read().1);
    shell.prints("\n__KANGENTIC_END__ 0\n").await;
    closes(&shell, 0).await;
    let stdout = [
        "{\"id\":1,\"result\":{}}",
        "diagnostic {\"id\":2,\"result\":{}}",
        "{\"id\":\"2\",\"result\":{}}",
        "{\"id\":2,\"method\":\"server/request\"}",
        "{\"id\":2,\"result\":{\"hooks\":[]}}",
        "",
    ]
    .join("\n");
    assert_eq!(
        answer(result).await,
        json!({ "code": 0, "stdout": stdout, "stderr": "", "timedOut": false })
    );
}

#[tokio::test(start_paused = true)]
async fn closes_the_input_at_once_when_there_is_none() {
    let (mut shell, _result) =
        run(json!({ "file": "cat", "args": [], "stdinCloseAfterReplyId": 2, "timeoutMs": 3000 }))
            .await;
    assert_eq!(shell.read(), (String::new(), true));
}

#[tokio::test(start_paused = true)]
async fn stops_a_program_that_outlives_its_time() {
    let (shell, result) = run(app_server()).await;
    shell
        .prints("__KANGENTIC_BEGIN__\n{\"id\":1,\"result\":{}}\n")
        .await;
    sleep(Duration::from_millis(2990)).await;
    assert!(shell.stops().is_empty());
    sleep(Duration::from_millis(10)).await;
    assert_eq!(shell.stops(), [StopMode::TreeNow]);
    let killed = ProgramExit::Signal("SIGKILL".to_owned());
    shell.does(ProgramEvent::Closed(killed)).await;
    assert_eq!(
        answer(result).await,
        json!({ "code": null, "stdout": "{\"id\":1,\"result\":{}}\n", "stderr": "", "timedOut": true })
    );
}

/// `sh -c '(sleep 20 &); echo done'`: the shell exits, and the output stays open.
#[tokio::test(start_paused = true)]
async fn answers_two_seconds_after_the_exit_when_the_output_stays_open() {
    let (shell, result) = run(json!({ "file": "sh", "args": [], "timeoutMs": 15_000 })).await;
    shell
        .prints("__KANGENTIC_BEGIN__\ndone\n\n__KANGENTIC_END__ 0\n")
        .await;
    shell.does(ProgramEvent::Exited(ProgramExit::Code(0))).await;
    sleep(Duration::from_millis(1990)).await;
    assert!(!result.is_finished());
    sleep(Duration::from_millis(20)).await;
    assert!(result.is_finished());
    assert_eq!(
        answer(result).await,
        json!({ "code": 0, "stdout": "done\n", "stderr": "", "timedOut": false })
    );
}

/// Node ends each stream's decoder with the stream, so half a character is there although nothing closed.
#[tokio::test(start_paused = true)]
async fn keeps_half_a_character_of_an_error_output_that_ended() {
    let (shell, result) = run(json!({ "file": "sh", "args": [], "timeoutMs": 15_000 })).await;
    shell
        .prints("__KANGENTIC_BEGIN__\ndone\n\n__KANGENTIC_END__ 0\n")
        .await;
    shell.complains(b"cut \xe2\x82").await;
    shell.does(ProgramEvent::ErrorOutputEnded).await;
    shell.does(ProgramEvent::Exited(ProgramExit::Code(0))).await;
    assert_eq!(
        answer(result).await,
        json!({ "code": 0, "stdout": "done\n", "stderr": "cut \u{FFFD}", "timedOut": false })
    );
}

#[tokio::test(start_paused = true)]
async fn stops_a_program_that_prints_too_much() {
    let (shell, result) = run(json!({ "file": "yes", "args": [], "timeoutMs": 60_000 })).await;
    shell.prints("__KANGENTIC_BEGIN__\n").await;
    for _ in 0..8 {
        assert!(shell.stops().is_empty());
        shell.prints(vec![b'y'; 1024 * 1024]).await;
    }
    assert_eq!(shell.stops(), [StopMode::TreeNow]);
    shell.prints("y").await;
    closes(&shell, 0).await;
    let answer = answer(result).await;
    assert_eq!(
        answer["error"],
        "The program printed more than 8 MB, so it was stopped."
    );
    assert_eq!(answer["code"], Value::Null);
    assert_eq!(
        answer["stdout"].as_str().unwrap().len(),
        8 * 1024 * 1024 + 1
    );
    assert_eq!(shell.stops().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn says_the_shell_ended_first_or_never_started() {
    let request = json!({ "file": "codex", "args": [], "timeoutMs": 10_000 });
    let (shell, result) = run(request.clone()).await;
    shell.prints("bash: cannot start\n").await;
    closes(&shell, 2).await;
    let first = answer(result).await;
    assert_eq!(
        first["error"],
        "The host's shell (bash) ended before running codex (exit 2)."
    );

    let (shell, result) = run(request.clone()).await;
    let killed = ProgramExit::Signal("SIGKILL".to_owned());
    shell.does(ProgramEvent::Closed(killed)).await;
    let second = answer(result).await;
    assert_eq!(
        second["error"],
        "The host's shell (bash) ended before running codex."
    );

    let programs = FakePrograms::default();
    programs.refuse(RemoteError::new("spawn /bin/bash ENOENT").with_code("ENOENT"));
    let third = answer(spawn(programs, request)).await;
    assert_eq!(
        third,
        json!({ "code": null, "stdout": "", "stderr": "", "timedOut": false, "error": "spawn /bin/bash ENOENT" })
    );
}

#[tokio::test(start_paused = true)]
async fn says_the_folder_is_missing() {
    let programs = FakePrograms::default();
    let request = json!({ "cwd": "/home/none", "file": "true", "args": [], "timeoutMs": 10_000 });
    let missing = answer(spawn(programs.clone(), request)).await;
    assert_eq!(
        missing["error"],
        "The folder /home/none does not exist on this host, so true was not run."
    );
    settle().await;
    assert!(programs.started().is_none());
}

/// Once the program's part is over, what the shell prints is no reply, and the input is not closed for it.
#[tokio::test(start_paused = true)]
async fn a_reply_after_the_closing_marker_is_none() {
    let (mut shell, _result) = run(app_server()).await;
    shell.read();
    shell
        .prints("__KANGENTIC_BEGIN__\n__KANGENTIC_END__ 1\n")
        .await;
    shell.prints("{\"id\":2,\"result\":{}}\n").await;
    assert!(!shell.read().1);
}

#[tokio::test(start_paused = true)]
async fn half_a_character_of_an_output_that_ended_is_kept() {
    let (shell, result) = run(json!({ "file": "sh", "args": [], "timeoutMs": 15_000 })).await;
    shell.prints(b"__KANGENTIC_BEGIN__\ncut \xe2\x82").await;
    shell.does(ProgramEvent::OutputEnded).await;
    shell.does(ProgramEvent::Exited(ProgramExit::Code(0))).await;
    assert_eq!(answer(result).await["stdout"], "cut \u{FFFD}");
}

#[tokio::test(start_paused = true)]
async fn a_shell_that_fails_is_answered_with_why_and_what_it_complained() {
    let (shell, result) = run(json!({ "file": "sh", "args": [], "timeoutMs": 15_000 })).await;
    shell.complains("why\n").await;
    shell
        .does(ProgramEvent::Failed(RemoteError::new("read ECONNRESET")))
        .await;
    assert_eq!(
        answer(result).await,
        json!({
            "code": null, "stdout": "", "stderr": "why\n", "timedOut": false,
            "error": "read ECONNRESET",
        })
    );
}

#[tokio::test(start_paused = true)]
async fn a_shell_whose_end_is_never_told_is_answered_with_what_it_printed() {
    let (shell, result) = run(json!({ "file": "sh", "args": [], "timeoutMs": 15_000 })).await;
    shell
        .prints("__KANGENTIC_BEGIN__\ndone\n\n__KANGENTIC_END__ 3\n")
        .await;
    drop(shell);
    let answer = answer(result).await;
    assert_eq!(
        (&answer["code"], &answer["stdout"]),
        (&json!(3), &json!("done\n"))
    );
}

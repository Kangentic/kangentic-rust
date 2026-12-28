//! The recordings, and the cases of `tests/unit/wsl-distro.test.ts` about what is kept.

use super::*;
use crate::utility_process::off_main_exec::ExecFailure;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::sync::Notify;

use kangentic_port_fixtures::load;

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

const ENVIRONMENT_OUTPUT: &str =
    "hello\n__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/usr/bin\n__KANGENTIC_ENV_END__\n";
const PATHS_OUTPUT: &str =
    "\\\\wsl.localhost\\Ubuntu\\home\\dev\r\n\\\\wsl.localhost\\Ubuntu\\\r\nnat\r\n";

#[derive(Default)]
struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn printed(stdout: &str) -> Result<ExecOutput, ExecError> {
    Ok(ExecOutput {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    })
}

fn failed(message: &str, stdout: &str, stderr: &str) -> ExecError {
    ExecError::Failed(Box::new(ExecFailure {
        message: message.to_owned(),
        code: None,
        exit_code: Some(1),
        killed: false,
        signal: None,
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
        cmd: None,
    }))
}

type Calls = Arc<Mutex<Vec<Vec<String>>>>;

/// Distros whose `wsl.exe` prints one text for each script, in order.
fn distros_that_print(
    answers: Vec<Result<ExecOutput, ExecError>>,
) -> (WslDistros, Calls, Arc<TestClock>) {
    let calls = Calls::default();
    let (seen, answers) = (Arc::clone(&calls), Mutex::new(answers.into_iter()));
    let run: WslExec = Arc::new(move |args, _timeout| {
        lock(&seen).push(args);
        let answer = lock(&answers).next().unwrap();
        async { answer }.boxed()
    });
    let clock = Arc::new(TestClock::default());
    (WslDistros::new(run, clock.clone()), calls, clock)
}

#[test]
fn reads_what_the_scripts_print_as_the_original() {
    for case in load(FOLDER, "wsl-output") {
        let text: String = case.argument(0);
        let running: Vec<String> = {
            let mut names: Vec<_> = parse_running_distro_names(&text).into_iter().collect();
            names.sort();
            names
        };
        let environment: Vec<(String, String)> =
            parse_interactive_environment(&text).into_iter().collect();
        case.assert_returns(&(environment, parse_paths_and_mode(&text), running));
    }
}

#[test]
fn describes_a_failure_as_the_original() {
    for case in load(FOLDER, "wsl-failure") {
        let [message, stdout, stderr]: [String; 3] =
            [case.argument(0), case.argument(1), case.argument(2)];
        case.assert_returns(&describe_wsl_failure(&failed(&message, &stdout, &stderr)));
    }
}

/// The keys in the order the read sets them.
fn as_read(facts: &WslDistroFacts) -> serde_json::Value {
    serde_json::json!({
        "distro": facts.distro,
        "homeLinux": facts.home_linux,
        "interactivePath": facts.interactive_path,
        "env": facts.env,
        "homeUnc": facts.home_unc,
        "uncRoot": facts.unc_root,
        "networkingMode": facts.networking_mode,
    })
}

#[tokio::test]
async fn reads_a_distro_as_the_original() {
    for case in load(FOLDER, "wsl-facts") {
        let outputs: Vec<Option<String>> = case.argument(1);
        let answers = outputs.iter().map(|output| match output {
            Some(output) => printed(output),
            None => Err(failed("Command failed: wsl.exe", "", "no such distro\r\n")),
        });
        let (distros, calls, _) = distros_that_print(answers.collect());
        let distro: String = case.argument(0);
        let result = distros.resolve_facts(&distro).await;
        let calls: Vec<(Vec<String>, u64)> = lock(&calls)
            .iter()
            .map(|args| (args.clone(), 30_000))
            .collect();
        case.assert_returns(&(
            result.as_ref().ok().map(as_read),
            result.as_ref().err().map(ToString::to_string),
            calls,
        ));
    }
}

#[tokio::test]
async fn reads_a_distro_once_until_it_is_invalidated_and_keeps_no_failure() {
    let one_read = || [printed(ENVIRONMENT_OUTPUT), printed(PATHS_OUTPUT)];
    let failure = Err(failed("x", "", "There is no distribution"));
    let answers = [
        one_read().to_vec(),
        vec![failure],
        one_read().to_vec(),
        one_read().to_vec(),
    ]
    .concat();
    let (distros, calls, _) = distros_that_print(answers);
    distros.resolve_facts("Ubuntu").await.unwrap();
    distros.resolve_facts("Ubuntu").await.unwrap();
    assert_eq!(lock(&calls).len(), 2);
    distros.resolve_facts("Debian").await.unwrap_err();
    assert_eq!(
        distros.resolve_facts("Debian").await.unwrap().distro,
        "Debian"
    );
    assert_eq!(lock(&calls).len(), 5);
    distros.invalidate();
    assert_eq!(distros.peek_facts("Ubuntu"), None);
    distros.resolve_facts("Ubuntu").await.unwrap();
    assert_eq!(lock(&calls).len(), 7);
}

#[tokio::test]
async fn peeks_only_at_a_read_that_ended_and_was_not_invalidated() {
    let gate = Arc::new(Notify::new());
    let opened = Arc::clone(&gate);
    let run: WslExec = Arc::new(move |args, _timeout| {
        let gate = Arc::clone(&opened);
        async move {
            gate.notified().await;
            printed(if args.len() > 6 {
                PATHS_OUTPUT
            } else {
                ENVIRONMENT_OUTPUT
            })
        }
        .boxed()
    });
    let distros = WslDistros::new(run, Arc::new(TestClock::default()));
    let let_it_run = async || {
        for _ in 0..2 {
            tokio::task::yield_now().await;
            gate.notify_one();
        }
    };
    let read = distros.resolve_facts("Ubuntu");
    assert_eq!(distros.peek_facts("Ubuntu"), None);
    let_it_run().await;
    let facts = read.await.unwrap();
    assert_eq!(distros.peek_facts("Ubuntu"), Some(facts));
    assert_eq!(distros.peek_facts("Debian"), None);
    distros.invalidate();
    let read = distros.resolve_facts("Ubuntu");
    distros.invalidate();
    let_it_run().await;
    read.await.unwrap();
    assert_eq!(distros.peek_facts("Ubuntu"), None);
}

#[tokio::test]
async fn asks_for_the_running_distros_again_after_five_seconds() {
    let answers = vec![
        printed("d\0ocker-desktop\r\n"),
        printed("Ubuntu\ndocker-desktop\n"),
        Err(failed("spawn wsl.exe ENOENT", "", "")),
    ];
    let (distros, calls, clock) = distros_that_print(answers);
    for (now, running) in [
        (1_000, false),
        (5_999, false),
        (6_000, true),
        (11_000, false),
    ] {
        clock.0.store(now, Ordering::SeqCst);
        assert_eq!(distros.is_running("ubuntu").await, running, "at {now}");
    }
    let calls = lock(&calls);
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0], ["-l", "--running", "-q"]);
}

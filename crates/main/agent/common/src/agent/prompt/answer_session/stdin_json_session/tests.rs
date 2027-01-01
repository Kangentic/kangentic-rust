//! The cases of `answer-session-stdin-json.test.ts`, for a CLI that speaks a language simpler than Claude's.

use super::*;
use crate::Platform;
use crate::agent::cli::cli_print::tests::{Bench, settle};
use crate::process::ExitStatus;
use crate::process::fake::{Asked, FakeChild};

/// `text:...` is more of the answer, `end:...` the whole of it, and `error:...` what went wrong.
fn options() -> StdinJsonSessionOptions {
    StdinJsonSessionOptions {
        start: CliStart {
            cli_path: "/bin/agent".to_owned(),
            args: vec!["--print".to_owned()],
            cwd: "/run".to_owned(),
            ..CliStart::default()
        },
        format_turn: Box::new(|prompt| format!("<{prompt}>")),
        create_reducer: Box::new(|| {
            Box::new(|line| {
                let text = line.strip_prefix("text:").map(str::to_owned);
                text.map(|text| AnswerStreamEvent::Text { text })
                    .into_iter()
                    .collect()
            })
        }),
        is_turn_end: Box::new(|line| line.starts_with("end:") || line.starts_with("error:")),
        extract_answer: Box::new(|lines| {
            let last = lines.split('\n').next_back().unwrap_or_default();
            match last.strip_prefix("error:") {
                Some(message) => Err(message.to_owned()),
                None => Ok(last["end:".len()..].to_owned()),
            }
        }),
        on_line: None,
        turn_timeout: Duration::from_secs(1),
        turn_output_budget: 200,
    }
}

fn open(options: StdinJsonSessionOptions) -> (Bench, Arc<FakeChild>, Arc<dyn AnswerSession>) {
    let bench = Bench::on(Platform::Linux);
    let session = open_stdin_json_session(&bench.runs, options).unwrap();
    let child = bench.processes.last();
    child.tell(ChildEvent::Spawned);
    (bench, child, session)
}

fn heard() -> (Arc<Mutex<Vec<String>>>, OnAnswerEvent) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&heard);
    let on_event = move |event| match event {
        AnswerStreamEvent::Text { text } | AnswerStreamEvent::Tool { name: text } => {
            lock(&events).push(text);
        }
    };
    (heard, Box::new(on_event))
}

fn failed(
    message: &str,
    failure: AnswerSessionFailure,
    before_text: bool,
) -> Result<String, AnswerSessionError> {
    Err(AnswerSessionError::new(message, failure, before_text))
}

#[tokio::test(start_paused = true)]
async fn answers_turn_after_turn_and_streams_each() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&lines);
    let (_bench, child, session) = open(StdinJsonSessionOptions {
        on_line: Some(Box::new(move |line| lock(&seen).push(line.to_owned()))),
        ..options()
    });
    assert_eq!(session.ready().await, Ok(()));
    child.prints("init\n\n");
    settle().await;
    assert_eq!(*lock(&lines), ["init"]);
    let (events, on_event) = heard();
    let answer = session.ask("one", Some(on_event));
    assert_eq!(child.asked(), [Asked::Write("<one>\n".to_owned())]);
    assert!(session.is_busy());
    assert_eq!(
        session.ask("again", None).await,
        failed(
            "a question is already in flight",
            AnswerSessionFailure::Busy,
            true
        )
    );
    let printed = "text:Ship \u{2192} \r\ntext:done\nend: Ship \u{2192} done \n";
    child.tell(ChildEvent::Stdout(printed.as_bytes()[..11].to_vec()));
    settle().await;
    assert!(lock(&events).is_empty() && session.is_busy());
    child.tell(ChildEvent::Stdout(printed.as_bytes()[11..].to_vec()));
    assert_eq!(answer.await, Ok("Ship \u{2192} done".to_owned()));
    assert_eq!(*lock(&events), ["Ship \u{2192} ", "done"]);
    assert!(!session.is_busy());
    let second = session.ask("two", None);
    child.prints("end:TWO\n");
    assert_eq!(second.await, Ok("TWO".to_owned()));
    assert!(session.is_alive());
}

#[tokio::test(start_paused = true)]
async fn tells_a_failure_of_the_agent_from_the_end_of_its_process() {
    let (_bench, child, session) = open(options());
    let answer = session.ask("q", None);
    child.prints("error:Model not available\n");
    assert_eq!(
        answer.await,
        failed("Model not available", AnswerSessionFailure::Agent, true)
    );
    let answer = session.ask("q", None);
    child.prints("text:x\nend:  \n");
    assert_eq!(
        answer.await,
        failed(
            "the agent returned nothing",
            AnswerSessionFailure::Agent,
            false
        )
    );
    assert!(session.is_alive());
    let answer = session.ask("q", None);
    child.prints("text:Half an ans\n");
    child.complains("Error: connection refused\n");
    child.exits(1);
    assert_eq!(
        answer.await,
        failed(
            "the agent exited 1: Error: connection refused",
            AnswerSessionFailure::Exited,
            false
        )
    );
    session.exited().await;
    assert!(!session.is_alive());
    assert_eq!(
        session.ask("q", None).await,
        failed(
            "the answering process has ended",
            AnswerSessionFailure::Exited,
            true
        )
    );
}

#[tokio::test(start_paused = true)]
async fn tells_that_the_process_did_not_start() {
    let bench = Bench::on(Platform::Linux);
    let session = open_stdin_json_session(&bench.runs, options()).unwrap();
    let answer = session.ask("q", None);
    let error = NodeError {
        message: "spawn /bin/agent ENOENT".to_owned(),
        code: Some("ENOENT".to_owned()),
    };
    let child = bench.processes.last();
    child.tell(ChildEvent::Failed(error.clone()));
    child.tell(ChildEvent::Close(ExitStatus::default()));
    assert_eq!(
        answer.await,
        failed(
            "spawn /bin/agent ENOENT",
            AnswerSessionFailure::Exited,
            true
        )
    );
    assert_eq!(session.ready().await, Err(error));
    session.exited().await;
}

#[tokio::test(start_paused = true)]
async fn ends_the_process_after_a_turn_too_long_or_too_large() {
    let (bench, _child, session) = open(options());
    let answer = session.ask("q", None);
    assert_eq!(
        answer.await,
        failed("the agent timed out", AnswerSessionFailure::Timeout, true)
    );
    assert!(!session.is_alive());
    assert_eq!(bench.processes.signals().len(), 1);

    let (bench, child, session) = open(options());
    let answer = session.ask("q", None);
    child.prints(&format!("text:{}\n", "x".repeat(300)));
    assert_eq!(
        answer.await,
        failed(
            "the answer ran past its output budget",
            AnswerSessionFailure::Budget,
            true
        )
    );
    assert!(!session.is_alive());
    settle().await;
    assert_eq!(bench.processes.signals().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn does_not_time_out_a_turn_after_the_one_that_ended() {
    let (_bench, child, session) = open(options());
    let answer = session.ask("q", None);
    tokio::time::sleep(Duration::from_millis(900)).await;
    child.prints("end:ONE\n");
    assert_eq!(answer.await, Ok("ONE".to_owned()));
    let answer = session.ask("q", None);
    tokio::time::sleep(Duration::from_millis(900)).await;
    child.prints("end:TWO\n");
    assert_eq!(answer.await, Ok("TWO".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn is_disposed_once_also_from_inside_a_callback() {
    let (bench, child, session) = open(options());
    let ends = Arc::clone(&session);
    let answer = session.ask("q", Some(Box::new(move |_| ends.dispose())));
    child.prints("text:x\ntext:y\nend:z\n");
    assert_eq!(
        answer.await,
        failed(
            "the answering process was stopped",
            AnswerSessionFailure::Disposed,
            false
        )
    );
    session.dispose();
    assert_eq!(child.asked()[1..], [Asked::EndStdin]);
    assert_eq!(bench.processes.signals().len(), 1);
    child.exits(0);
    session.exited().await;
    assert_eq!(
        session.ask("again", None).await,
        failed(
            "the answering process has ended",
            AnswerSessionFailure::Disposed,
            true
        )
    );
}

#[tokio::test(start_paused = true)]
async fn is_never_ready_after_a_process_that_ended_without_saying_it_started() {
    let bench = Bench::on(Platform::Linux);
    let session = open_stdin_json_session(&bench.runs, options()).unwrap();
    bench
        .processes
        .last()
        .tell(ChildEvent::Close(ExitStatus::default()));
    session.exited().await;
    let ready = tokio::time::timeout(Duration::from_secs(3600), session.ready()).await;
    assert!(ready.is_err(), "{ready:?}");
}

#[tokio::test(start_paused = true)]
async fn answers_although_a_write_to_the_process_failed() {
    let (_bench, child, session) = open(options());
    let answer = session.ask("q", None);
    child.tell(ChildEvent::StdinFailed(NodeError {
        message: "write EPIPE".to_owned(),
        code: Some("EPIPE".to_owned()),
    }));
    child.prints("end:ONE\n");
    assert_eq!(answer.await, Ok("ONE".to_owned()));
}

/// Whoever is told that no text was seen may ask elsewhere, so none may show up afterwards.
#[tokio::test(start_paused = true)]
async fn shows_no_text_of_a_turn_that_was_ended_before_any_was_seen() {
    let (_bench, child, session) = open(StdinJsonSessionOptions {
        create_reducer: Box::new(|| {
            Box::new(|_| {
                vec![
                    AnswerStreamEvent::Tool {
                        name: "read".to_owned(),
                    },
                    AnswerStreamEvent::Text {
                        text: "late".to_owned(),
                    },
                ]
            })
        }),
        ..options()
    });
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (seen, ends) = (Arc::clone(&heard), Arc::clone(&session));
    let answer = session.ask(
        "q",
        Some(Box::new(move |event| {
            lock(&seen).push(event);
            ends.dispose();
        })),
    );
    child.prints("one line\n");
    assert_eq!(
        answer.await,
        failed(
            "the answering process was stopped",
            AnswerSessionFailure::Disposed,
            true
        )
    );
    let tool = AnswerStreamEvent::Tool {
        name: "read".to_owned(),
    };
    assert_eq!(*lock(&heard), [tool]);
}

/// The line that carries the last text also ends the turn, and whoever reads the text ends the session.
#[tokio::test(start_paused = true)]
async fn keeps_the_stop_when_the_session_is_ended_by_the_line_that_ends_the_turn() {
    let (_bench, child, session) = open(StdinJsonSessionOptions {
        is_turn_end: Box::new(|_| true),
        ..options()
    });
    let ends = Arc::clone(&session);
    let answer = session.ask("q", Some(Box::new(move |_| ends.dispose())));
    child.prints("text:x\n");
    assert_eq!(
        answer.await,
        failed(
            "the answering process was stopped",
            AnswerSessionFailure::Disposed,
            false
        )
    );
    child.exits(0);
    session.exited().await;
}

//! How terminals start and end.

use super::*;
use crate::spawn::testing::{OWN_PROGRAM, on_local_set};

fn on_windows() -> Setup {
    Setup {
        platform: Platform::Windows,
        ..Setup::default()
    }
}

const KILL: fn(u64) -> Value = |pty_id| json!({ "type": "kill", "ptyId": pty_id });

#[tokio::test(start_paused = true)]
async fn a_start_is_answered_with_its_pid_before_anything_it_prints() {
    on_local_set(async {
        let rig = rig();
        rig.show(&["session-1"]).await;
        let answer = rig
            .handle
            .handle_request("spawn", spawn_params(json!({ "args": ["-l"] })));
        assert_eq!(rig.terminals.starts.borrow().len(), 0);
        assert_eq!(
            answer.await.unwrap().unwrap(),
            json!({ "ok": true, "pid": ROOT_PID })
        );
        assert_eq!(rig.all(), [Value::Null; 0]);
        let started = json!(["bash", ["-l"], "/mock/project", 120, 30, "xterm-256color"]);
        assert_eq!(*rig.terminals.starts.borrow(), [started]);

        let raw = rig
            .answer(
                "spawnRaw",
                raw_spawn_params(json!({ "args": "--one line" })),
            )
            .await;
        assert_eq!(raw, json!({ "ok": true, "pid": ROOT_PID + 1 }));
        let terminal = rig.newest();
        rig.feed(&terminal, "Select model").await;
        rig.exit(&terminal, 0).await;
        assert_eq!(
            rig.all(),
            [
                json!({ "type": "rawData", "ptyId": 9, "data": "Select model" }),
                json!({ "type": "rawExit", "ptyId": 9, "exitCode": 0, "signal": null }),
            ]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_transcript_is_written_before_the_exit_is_told() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "hello from the agent").await;
        assert_eq!(rig.transcripts.text(), "");
        rig.exit(&terminal, 0).await;
        let kept = ("project-1", "session-1", "hello from the agent");
        let kept = (kept.0.to_owned(), kept.1.to_owned(), kept.2.to_owned());
        assert_eq!(*rig.transcripts.kept.borrow(), [kept]);
        assert_eq!(rig.kinds().last().unwrap(), "exit");

        let terminal = rig
            .spawn(json!({ "ptyId": 2, "sessionId": "terminal", "transient": true }))
            .await;
        rig.feed(&terminal, "a Command Terminal keeps none").await;
        rig.exit(&terminal, 0).await;
        assert_eq!(rig.transcripts.kept.borrow().len(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_a_running_program_printed_is_written_within_30_seconds() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "a little").await;
        after(29_000).await;
        assert_eq!(rig.transcripts.text(), "");
        // Nothing more is printed and nobody asks.
        after(1_500).await;
        assert_eq!(rig.transcripts.text(), "a little");
        rig.feed(&terminal, " more").await;
        after(30_500).await;
        assert_eq!(rig.transcripts.text(), "a little more");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_task_that_takes_the_id_of_a_command_terminal_keeps_its_transcript() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({ "transient": true })).await;
        rig.feed(&terminal, "typed in private").await;
        rig.exit(&terminal, 0).await;
        let terminal = rig.spawn(json!({ "ptyId": 2 })).await;
        rig.feed(&terminal, "of the task").await;
        rig.exit(&terminal, 0).await;
        assert_eq!(rig.transcripts.text(), "of the task");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_app_can_have_a_transcript_written_while_the_program_runs() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "so far").await;
        let finalize =
            |session_id| json!({ "type": "finalizeTranscript", "sessionId": session_id });
        rig.command(finalize("another")).await;
        assert_eq!(rig.transcripts.text(), "");
        rig.command(finalize("session-1")).await;
        assert_eq!(rig.transcripts.text(), "so far");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_exit_says_which_signal_ended_the_shell() {
    on_local_set(async {
        for (signal, told) in [
            (Some(9), json!(9)),
            (Some(0), Value::Null),
            (None, Value::Null),
        ] {
            let rig = rig();
            let terminal = rig.spawn(json!({})).await;
            rig.exit_with(&terminal, 0, signal).await;
            let exit = json!({
                "type": "exit", "ptyId": 1, "sessionId": "session-1", "exitCode": 0, "signal": told,
            });
            assert_eq!(rig.of("exit"), [exit]);
            // Of a terminal that is no session it is told as it is.
            let raw = rig.spawn_raw(json!({})).await;
            rig.exit_with(&raw, 0, signal).await;
            assert_eq!(rig.of("rawExit")[0]["signal"], json!(signal));
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn output_outlives_its_terminal_and_is_carried_into_the_next_session() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "output of the first launch").await;
        rig.exit(&terminal, 0).await;
        assert_eq!(
            rig.raw_scrollback("session-1").await,
            "output of the first launch"
        );

        let next =
            json!({ "ptyId": 2, "sessionId": "session-2", "carryoverFromSessionId": "session-1" });
        let terminal = rig.spawn(next).await;
        rig.feed(&terminal, "output of the second").await;
        let whole = rig.raw_scrollback("session-2").await;
        assert!(
            whole.contains("output of the first launch") && whole.ends_with("output of the second")
        );
        let own = json!({ "sessionId": "session-2", "ownOutputOnly": true });
        assert_eq!(
            rig.answer("getRawScrollback", own).await,
            "output of the second"
        );
        assert_eq!(
            rig.raw_scrollback("session-1").await,
            "output of the first launch"
        );

        rig.command(json!({ "type": "removeSession", "sessionId": "session-1" }))
            .await;
        assert_eq!(rig.raw_scrollback("session-1").await, "");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_start_hands_the_carried_output_back() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "previous output").await;
        rig.exit(&terminal, 0).await;
        let next = || {
            spawn_params(
                json!({ "ptyId": 2, "sessionId": "new", "carryoverFromSessionId": "session-1" }),
            )
        };

        let refused = RemoteError::new("File not found: bash").with_code("ENOENT");
        *rig.terminals.failure.borrow_mut() = Some(StartFailure::Refused(refused));
        let answer = rig.answer("spawn", next()).await;
        assert_eq!(answer["ok"], false);
        assert_eq!(answer["previousScrollback"], "previous output");
        assert_eq!(answer["error"]["message"], "File not found: bash");
        assert_eq!(answer["error"]["code"], "ENOENT");

        *rig.terminals.failure.borrow_mut() = Some(StartFailure::NotStarted { code: 267 });
        let answer = rig.answer("spawn", next()).await;
        assert_eq!(
            answer["error"]["message"],
            "Cannot create process, error code: 267"
        );
        assert_eq!(answer["previousScrollback"], "previous output");
        assert!(rig.core.sessions.borrow().get("new").is_none());
        assert_eq!(rig.core.live_pty_count(), 0);

        *rig.terminals.failure.borrow_mut() = Some(StartFailure::NotStarted { code: 2 });
        let raw = rig.answer("spawnRaw", raw_spawn_params(json!({}))).await;
        assert_eq!(raw["ok"], false);
        assert_eq!(
            raw["error"]["message"],
            "Cannot create process, error code: 2"
        );
        assert_eq!(rig.of("handledError"), [Value::Null; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_refused_start_leaves_the_session_as_it_was_and_a_failed_one_ends_it() {
    on_local_set(async {
        let refused = StartFailure::Refused(RemoteError::new("File not found: bash"));
        for (failure, stays) in [
            (refused, true),
            (StartFailure::NotStarted { code: 2 }, false),
        ] {
            let rig = rig();
            let terminal = rig.spawn(json!({})).await;
            rig.feed(&terminal, "before").await;
            *rig.terminals.failure.borrow_mut() = Some(failure);
            let answer = rig
                .answer("spawn", spawn_params(json!({ "ptyId": 2 })))
                .await;
            assert_eq!(answer["ok"], false);
            let kept = if stays { "before" } else { "" };
            assert_eq!(rig.raw_scrollback("session-1").await, kept);
            assert_eq!(rig.core.sessions.borrow().contains_key("session-1"), stays);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn this_app_is_never_started_in_a_terminal() {
    on_local_set(async {
        let rig = rig();
        let own = json!({ "file": OWN_PROGRAM });
        for (method, params) in [
            ("spawn", spawn_params(own.clone())),
            ("spawnRaw", raw_spawn_params(own.clone())),
        ] {
            let answer = rig.answer(method, params).await;
            assert_eq!(answer["ok"], false);
            let message = "The pty host does not launch its own executable";
            assert_eq!(answer["error"]["message"], message);
        }
        assert_eq!(rig.terminals.starts.borrow().len(), 0);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_project_is_closed_once_its_database_is_let_go_of() {
    on_local_set(async {
        let rig = rig();
        let closed = rig
            .handle
            .handle_request("closeProject", json!({ "projectId": "project-1" }));
        let closed = tokio::task::spawn_local(closed);
        settle().await;
        assert!(!closed.is_finished());
        let (project_id, close) = rig.transcripts.closing.borrow_mut().remove(0);
        assert_eq!(project_id, "project-1");
        close.send(()).unwrap();
        assert_eq!(closed.await.unwrap().unwrap(), Some(json!(true)));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_console_is_let_go_of_once_its_program_has_ended() {
    on_local_set(async {
        for (is_raw, is_killed) in [(false, false), (false, true), (true, false), (true, true)] {
            let rig = rig_with(on_windows());
            let terminal = if is_raw {
                rig.spawn_raw(json!({ "ptyId": 1 })).await
            } else {
                rig.spawn(json!({})).await
            };
            if is_killed {
                // A second kill of one console damages the memory of Windows' console host.
                rig.command(KILL(1)).await;
                rig.command(KILL(1)).await;
                assert_eq!(terminal.called(), ["kill"]);
            }
            rig.exit(&terminal, 0).await;
            assert_eq!(terminal.count("release"), 0);
            after(1_000).await;
            let called: &[&str] = if is_killed {
                &["kill", "release"]
            } else {
                &["release"]
            };
            assert_eq!(terminal.called(), called);
        }

        // Elsewhere there is none.
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.exit(&terminal, 0).await;
        assert_eq!(terminal.called(), [""; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn input_a_terminal_took_and_lost_is_reported_once_while_it_runs() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Before {
        Nothing,
        Kill,
        Shutdown,
    }
    on_local_set(async {
        for (is_raw, before) in [
            (false, Before::Nothing),
            (true, Before::Nothing),
            (false, Before::Kill),
            (true, Before::Kill),
            (false, Before::Shutdown),
        ] {
            let rig = rig();
            let terminal = if is_raw {
                rig.spawn_raw(json!({ "ptyId": 1 })).await
            } else {
                rig.spawn(json!({})).await
            };
            match before {
                Before::Nothing => {}
                Before::Kill => rig.command(KILL(1)).await,
                Before::Shutdown => rig.command(json!({ "type": "shutdown" })).await,
            }
            let failed = terminal.input_failed.take().unwrap();
            failed.send(io::ErrorKind::WouldBlock.into()).unwrap();
            settle().await;
            let reported = rig.of("handledError");
            if before == Before::Nothing {
                assert_eq!(reported.len(), 1);
                assert_eq!(reported[0]["code"], "console_input_write");
                assert_eq!(reported[0]["error"]["message"], "write EAGAIN");
                assert_eq!(reported[0]["error"]["code"], "EAGAIN");
            } else {
                assert_eq!(reported, [Value::Null; 0], "{before:?}");
            }
        }
    })
    .await;
}

/// The quit stops a question to an agent's program, and the search for models then asks for a terminal with that program.
#[tokio::test(start_paused = true)]
async fn a_host_that_ends_kills_its_raw_terminals_and_opens_no_other() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn_raw(json!({ "ptyId": 1 })).await;
        rig.command(json!({ "type": "shutdown" })).await;
        assert_eq!(terminal.count("kill"), 1);
        let late = raw_spawn_params(json!({ "ptyId": 2 }));
        let answer = rig.answer("spawnRaw", late).await;
        assert_eq!(answer["ok"], false, "{answer}");
        assert_eq!(rig.terminals.started.borrow().len(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_kill_that_fails_is_reported_unless_the_program_is_gone() {
    on_local_set(async {
        for (code, is_reported) in [("ESRCH", false), ("EACCES", false), ("EPERM", true)] {
            let rig = rig();
            let terminal = rig.spawn(json!({})).await;
            let error = RemoteError::new(format!("kill {code}")).with_code(code);
            *terminal.kill_error.borrow_mut() = Some(error);
            rig.command(KILL(1)).await;
            let codes: Vec<_> = rig
                .of("handledError")
                .iter()
                .map(|event| text(&event["code"]))
                .collect();
            let expected: &[&str] = if is_reported { &["pty_kill"] } else { &[] };
            assert_eq!(codes, expected);
        }
    })
    .await;
}

/// The app may ask again before the terminal has told that it ended.
#[tokio::test(start_paused = true)]
async fn a_terminal_that_was_sent_a_kill_is_not_killed_again() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        for _ in 0..2 {
            rig.command(json!({ "type": "kill", "ptyId": 1 })).await;
        }
        assert_eq!(terminal.count("kill"), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_kill_drops_what_is_still_to_be_typed() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let paste = "q".repeat(20 * 1024);
        let write =
            json!({ "type": "enqueueWrite", "ptyId": 1, "data": paste, "origin": "system" });
        rig.handle.handle_command(PtyCommand(object(write)));
        rig.handle.handle_command(PtyCommand(object(KILL(1))));
        after(1_000).await;
        assert_eq!(terminal.count("kill"), 1);
        assert_eq!(terminal.written().len(), 1);
        assert_eq!(rig.answer("drainWrites", json!({ "ptyId": 1 })).await, true);
    })
    .await;
}

fn enqueue(data: &str) -> PtyCommand {
    let write = json!({ "type": "enqueueWrite", "ptyId": 1, "data": data, "origin": "system" });
    PtyCommand(object(write))
}

#[tokio::test(start_paused = true)]
async fn a_failed_write_drops_the_rest_and_the_next_text_is_typed() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let paste = "q".repeat(20 * 1024);
        rig.handle.handle_command(enqueue(&paste));
        tokio::task::yield_now().await;
        assert_eq!(terminal.written().len(), 1);
        terminal
            .write_error
            .set(Some(io::ErrorKind::BrokenPipe.into()));
        after(1_000).await;
        assert_eq!(terminal.written().len(), 1);
        assert_eq!(rig.answer("drainWrites", json!({ "ptyId": 1 })).await, true);
        rig.handle.handle_command(enqueue("next"));
        settle().await;
        assert_eq!(terminal.written()[1..], ["next"]);
        // The original hears of it from the terminal and not from the write.
        assert_eq!(rig.of("handledError"), [Value::Null; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_emptied_a_dropped_queue_leaves_the_next_one_alone() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let paste = "q".repeat(20 * 1024);
        rig.handle.handle_command(enqueue(&paste));
        rig.handle.handle_command(PtyCommand(object(KILL(1))));
        rig.handle.handle_command(enqueue(&paste));
        let mut written = 2;
        while terminal.written().iter().map(String::len).sum::<usize>() < paste.len() {
            tokio::task::yield_now().await;
            let now = terminal.written().len();
            assert!(now <= written + 1, "{written} writes, and then {now}");
            written = now.max(written);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_sealed_terminal_loses_the_rest_of_a_paste() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.handle.handle_command(enqueue(&"q".repeat(20 * 1024)));
        let seal = json!({ "type": "sealUserInput", "ptyId": 1 });
        rig.handle.handle_command(PtyCommand(object(seal)));
        rig.handle.handle_command(enqueue("late"));
        after(1_000).await;
        assert_eq!(terminal.written().len(), 1);
        // The app's own keys, such as those that end the agent, still arrive.
        rig.command(json!({ "type": "write", "ptyId": 1, "data": "\u{3}" }))
            .await;
        assert_eq!(terminal.written()[1..], ["\u{3}"]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_terminal_is_resized_while_it_runs() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let raw = rig.spawn_raw(json!({})).await;
        let resize =
            |pty_id| json!({ "type": "resizePty", "ptyId": pty_id, "cols": 80, "rows": 24 });
        rig.command(resize(1)).await;
        rig.command(resize(9)).await;
        rig.exit(&terminal, 0).await;
        rig.command(resize(1)).await;
        assert_eq!(terminal.called(), ["resize 80x24"]);
        assert_eq!(raw.called(), ["resize 80x24"]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_new_size_that_does_not_reach_the_terminal_is_traced() {
    on_local_set(async {
        let traced = Rc::<RefCell<Vec<Value>>>::default();
        let kept = Rc::clone(&traced);
        let rig = rig_with(Setup {
            trace: Some(Box::new(move |session_id, event, detail| {
                kept.borrow_mut().push(json!([session_id, event, detail]));
            })),
            ..Setup::default()
        });
        let terminal = rig.spawn(json!({})).await;
        // Its program ended, and nobody was told yet.
        terminal.has_ended.set(true);
        rig.command(json!({ "type": "resizePty", "ptyId": 1, "cols": 80, "rows": 24 }))
            .await;
        let message = "Error: Cannot resize a pty that has already exited";
        let failed = json!({ "cols": 80, "rows": 24, "message": message });
        assert_eq!(
            traced.borrow().last().unwrap(),
            &json!(["session-1", "resize-failed", failed])
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_quit_writes_the_transcripts_and_leaves_the_sessions_to_the_app() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let raw = rig.spawn_raw(json!({})).await;
        rig.feed(&terminal, "unflushed text").await;
        rig.command(json!({ "type": "shutdown" })).await;
        assert_eq!(rig.transcripts.text(), "unflushed text");
        assert_eq!(terminal.called(), [""; 0]);
        assert_eq!(raw.called(), ["kill"]);
        assert_eq!(rig.core.live_child_count(), 2);
        rig.exit(&terminal, 0).await;
        rig.exit(&raw, 0).await;
        assert_eq!(rig.core.live_child_count(), 0);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_quit_waits_for_the_terminals_and_not_for_ever() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.command(json!({ "type": "shutdown" })).await;
        let handle = rig.handle.clone();
        let wait = tokio::task::spawn_local(async move {
            handle.wait_to_exit(Duration::from_millis(1_300)).await;
        });
        after(500).await;
        assert!(!wait.is_finished());
        rig.exit(&terminal, 0).await;
        after(100).await;
        assert!(wait.is_finished());

        rig.spawn(json!({ "ptyId": 2 })).await;
        let started = Instant::now();
        rig.handle.wait_to_exit(Duration::from_millis(1_300)).await;
        assert!((1_300..1_500).contains(&started.elapsed().as_millis()));
    })
    .await;
}

/// The app's own writes name the terminal, which can outlive its session.
#[tokio::test(start_paused = true)]
async fn what_is_written_to_a_terminal_without_a_session_is_typed_and_told_to_nobody() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let write =
            |data| json!({ "type": "enqueueWrite", "ptyId": 1, "data": data, "origin": "user" });
        rig.command(write("")).await;
        assert_eq!(terminal.called(), [""; 0]);
        assert_eq!(rig.of("userInput"), [""; 0]);
        rig.command(json!({ "type": "removeSession", "sessionId": "session-1" }))
            .await;
        rig.command(write("yes")).await;
        assert_eq!(terminal.written(), ["yes"]);
        assert_eq!(rig.of("userInput"), [""; 0]);
    })
    .await;
}

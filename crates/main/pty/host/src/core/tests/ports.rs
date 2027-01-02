//! The ports of the windows, and what is typed through them.

use proptest::prelude::*;

use super::*;
use crate::spawn::testing::on_local_set;

fn enqueue(data: &str, origin: &str) -> Value {
    json!({ "type": "enqueueWrite", "ptyId": 1, "data": data, "origin": origin })
}

#[tokio::test(start_paused = true)]
async fn a_key_from_a_window_reaches_the_terminal_at_once_and_counts_as_input() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.show(&["session-1"]).await;
        rig.feed(&terminal, "\x1b[?1049h").await;
        flush().await;
        rig.forget_events();
        rig.port.types("session-1", "x").await;
        assert_eq!(terminal.written(), ["x"]);
        terminal.print("echo of x");
        after(1).await;
        let echo = json!({ "type": "data", "sessionId": "session-1", "data": "echo of x" });
        assert_eq!(rig.port.received(), [echo]);
        assert_eq!(
            rig.kinds(),
            ["promptDraft", "userInput", "outputSeen", "data"]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn each_window_gets_the_sessions_it_shows_until_it_is_forgotten() {
    on_local_set(async {
        let rig = rig();
        let first = rig.spawn(json!({})).await;
        let second = rig.spawn(json!({ "ptyId": 2, "sessionId": "session-2" })).await;
        let other = FakePort::default();
        rig.handle.attach_renderer_port(2, other.host_end());
        rig.show(&["session-1"]).await;
        let both =
            json!({ "type": "setRendererFocus", "rendererId": 2, "sessionIds": ["session-1", "session-2"] });
        rig.command(both).await;
        first.print("one");
        second.print("two");
        flush().await;
        let one = json!({ "type": "data", "sessionId": "session-1", "data": "one" });
        assert_eq!(rig.port.received(), [one]);
        assert_eq!(other.received().len(), 2);

        rig.command(json!({ "type": "forgetRenderer", "rendererId": 2 }))
            .await;
        assert!(other.is_closed());
        rig.feed(&second, "after").await;
        flush().await;
        assert_eq!(other.received().len(), 2);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_key_from_one_of_two_windows_reaches_the_terminal_once_and_its_echo_both() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let other = FakePort::default();
        rig.handle.attach_renderer_port(2, other.host_end());
        rig.show(&["session-1"]).await;
        let shown =
            json!({ "type": "setRendererFocus", "rendererId": 2, "sessionIds": ["session-1"] });
        rig.command(shown).await;
        rig.port.types("session-1", "a").await;
        other.types("session-1", "b").await;
        assert_eq!(terminal.written(), ["a", "b"]);
        terminal.print("ab");
        flush().await;
        let echo = json!({ "type": "data", "sessionId": "session-1", "data": "ab" });
        assert_eq!(rig.port.received(), std::slice::from_ref(&echo));
        assert_eq!(other.received(), [echo]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_key_waits_for_the_paste_before_it() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let paste = format!("\x1b[200~{}\x1b[201~", "p".repeat(20 * 1024));
        let Value::Object(command) = enqueue(&paste, "system") else {
            unreachable!()
        };
        rig.handle.handle_command(PtyCommand(command));
        let drained = rig
            .handle
            .handle_request("drainWrites", json!({ "ptyId": 1 }));
        rig.port.types("session-1", "k").await;
        assert_eq!(drained.await.unwrap(), Some(json!(true)));
        let written = terminal.written();
        assert!(written.len() > 2);
        assert_eq!(written.concat(), format!("{paste}k"));
        // A terminal that is not there has nothing to wait for.
        assert_eq!(
            rig.answer("drainWrites", json!({ "ptyId": 77 })).await,
            true
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_sealed_terminal_takes_only_what_the_app_writes_directly() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.command(json!({ "type": "sealUserInput", "ptyId": 1 }))
            .await;
        rig.port
            .types("session-1", "typed during the exit grace")
            .await;
        rig.command(enqueue("queued after the seal", "system"))
            .await;
        rig.command(json!({ "type": "write", "ptyId": 1, "data": "\x1b" }))
            .await;
        assert_eq!(terminal.written(), ["\x1b"]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_message_nobody_can_read_is_left_alone() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        for message in [
            json!({ "type": "write", "sessionId": "session-1" }),
            json!({ "type": "ack", "sessionId": "session-1", "bytes": "many" }),
            json!({ "type": "other" }),
            json!({}),
        ] {
            rig.port.send(message).await;
        }
        assert_eq!(terminal.called(), [""; 0]);
    })
    .await;
}

fn ask_scrollback(window: u64, request: u64, settle: bool) -> Value {
    json!({ "sessionId": "session-1", "settle": settle, "rendererId": window, "requestId": request })
}

#[tokio::test(start_paused = true)]
async fn a_window_gets_its_scrollback_between_the_output_before_and_after_it() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.show(&["session-1"]).await;
        rig.feed(&terminal, "flushed before ").await;
        flush().await;
        rig.feed(&terminal, "pending at the sample").await;
        let answer = rig
            .answer("getScrollbackForRenderer", ask_scrollback(WINDOW, 7, false))
            .await;
        rig.feed(&terminal, "after the sample").await;
        flush().await;
        assert_eq!(answer, json!({ "sentToPort": true }));
        let received = rig.port.received();
        let kinds: Vec<_> = received
            .iter()
            .map(|message| text(&message["type"]))
            .collect();
        assert_eq!(kinds, ["data", "scrollback", "data"]);
        assert_eq!(received[1]["requestId"], 7);
        assert!(text(&received[1]["data"]).contains("pending at the sample"));
        assert_eq!(received[2]["data"], "after the sample");

        // A window without a port gets it through the app.
        let answer = rig
            .answer("getScrollbackForRenderer", ask_scrollback(99, 1, false))
            .await;
        assert_eq!(answer["sentToPort"], false);
        assert!(text(&answer["data"]).contains("pending at the sample"));
        assert_eq!(answer.get("isCut"), None);

        // It hears there too that it has only the end.
        for _ in 0..3 {
            let line = format!("{}\r\n", "x".repeat(256 * 1024));
            rig.feed(&terminal, &line).await;
        }
        let answer = rig
            .answer("getScrollbackForRenderer", ask_scrollback(99, 2, false))
            .await;
        assert_eq!(answer["isCut"], true);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_scrollback_goes_only_to_the_port_that_asked() {
    #[derive(Clone, Copy, PartialEq)]
    enum Meanwhile {
        Nothing,
        Reload,
        Close,
    }
    on_local_set(async {
        for meanwhile in [Meanwhile::Nothing, Meanwhile::Reload, Meanwhile::Close] {
            let rig = rig();
            let terminal = rig.spawn(json!({})).await;
            rig.feed(&terminal, "\x1b[?1049h\x1b[2Jheld for the redraw").await;
            after(15).await;
            rig.command(json!({ "type": "resizeBuffer", "sessionId": "session-1", "cols": 190, "rows": 30 }))
                .await;
            let answer = rig
                .handle
                .handle_request("getScrollbackForRenderer", ask_scrollback(WINDOW, 11, true));
            settle().await;
            assert_eq!(rig.port.received(), [Value::Null; 0]);
            let reloaded = FakePort::default();
            match meanwhile {
                Meanwhile::Nothing => {}
                Meanwhile::Reload => rig.handle.attach_renderer_port(WINDOW, reloaded.host_end()),
                Meanwhile::Close => rig.port.disconnects().await,
            }
            let answer = answer.await.unwrap().unwrap();
            assert_eq!(reloaded.received(), [Value::Null; 0]);
            if meanwhile == Meanwhile::Nothing {
                assert_eq!(answer, json!({ "sentToPort": true }));
                assert_eq!(rig.port.received()[0]["requestId"], 11);
            } else {
                assert_eq!(answer["sentToPort"], false);
                assert!(text(&answer["data"]).contains("held for the redraw"));
                assert_eq!(rig.port.received(), [Value::Null; 0]);
            }
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_window_that_gets_its_port_while_it_waits_has_the_scrollback_there() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "\x1b[?1049h\x1b[2Jheld for the redraw")
            .await;
        after(15).await;
        rig.command(
            json!({ "type": "resizeBuffer", "sessionId": "session-1", "cols": 190, "rows": 30 }),
        )
        .await;
        let answer = rig
            .handle
            .handle_request("getScrollbackForRenderer", ask_scrollback(2, 12, true));
        settle().await;
        let port = FakePort::default();
        rig.handle.attach_renderer_port(2, port.host_end());
        assert_eq!(answer.await.unwrap(), Some(json!({ "sentToPort": true })));
        assert_eq!(port.received()[0]["requestId"], 12);
    })
    .await;
}

fn drafts(rig: &Rig) -> Vec<Value> {
    let drafts = rig.of("promptDraft");
    drafts
        .into_iter()
        .map(|event| event["draft"].clone())
        .collect()
}

async fn draft_of(rig: &Rig, session_id: &str) -> Value {
    rig.answer("getPromptDraft", json!({ "sessionId": session_id }))
        .await
}

#[tokio::test(start_paused = true)]
async fn the_draft_follows_the_order_in_which_the_terminal_gets_the_text() {
    on_local_set(async {
        let rig = rig();
        rig.spawn(json!({})).await;
        rig.port.types("session-1", "instead").await;
        rig.port.types("session-1", " can").await;
        rig.command(enqueue("/pull-request", "system")).await;
        rig.command(enqueue("\r", "system")).await;
        assert_eq!(
            drafts(&rig),
            [json!("instead"), json!("instead can"), Value::Null]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_draft_counts_as_sent_only_after_enter() {
    on_local_set(async {
        for (key, sent) in [("\r", true), ("\x03", false), ("\x7f", false), ("\x1b\r", false)] {
            let rig = rig();
            rig.spawn(json!({})).await;
            rig.port.types("session-1", "h").await;
            rig.port.types("session-1", key).await;
            let emptied =
                json!({ "type": "promptDraft", "sessionId": "session-1", "draft": null, "sent": sent });
            assert_eq!(rig.of("promptDraft")[1], emptied, "{key:?}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_draft_goes_with_its_terminal_and_with_its_session() {
    on_local_set(async {
        let ends_with = async |rig: &Rig, removes: bool| {
            if removes {
                rig.command(json!({ "type": "removeSession", "sessionId": "session-1" }))
                    .await;
            } else {
                rig.exit(&rig.newest(), 0).await;
            }
        };
        for removes in [false, true] {
            let typed = rig();
            typed.spawn(json!({})).await;
            typed.port.types("session-1", "half a thought").await;
            ends_with(&typed, removes).await;
            assert_eq!(drafts(&typed), [json!("half a thought"), Value::Null]);
            assert_eq!(typed.of("promptDraft")[1]["sent"], false);
            assert_eq!(draft_of(&typed, "session-1").await, Value::Null);

            let silent = rig();
            silent.spawn(json!({})).await;
            ends_with(&silent, removes).await;
            assert_eq!(drafts(&silent), [Value::Null; 0]);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_draft_stays_when_the_terminal_before_exits_late() {
    on_local_set(async {
        let rig = rig();
        let replaced = rig.spawn(json!({})).await;
        rig.spawn(json!({ "ptyId": 2 })).await;
        rig.port.types("session-1", "half a thought").await;
        rig.exit(&replaced, 0).await;
        assert_eq!(drafts(&rig), ["half a thought"]);
        rig.port.types("session-1", "\x7f").await;
        assert_eq!(draft_of(&rig, "session-1").await, "half a though");
        assert_eq!(draft_of(&rig, "session-2").await, Value::Null);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn that_somebody_types_is_told_at_most_every_ten_seconds() {
    on_local_set(async {
        let rig = rig();
        rig.spawn(json!({})).await;
        // What the terminal in the window answers by itself, and what the app types.
        for reply in ["\x1b[?1;2c", "\x1b[24;80R", "\x1b[I", "\x1b[<0;10;5M"] {
            rig.port.types("session-1", reply).await;
        }
        rig.command(enqueue("/model sonnet\r", "system")).await;
        assert_eq!(rig.of("userInput"), [Value::Null; 0]);

        let told = |at: i64| json!({ "type": "userInput", "sessionId": "session-1", "at": at });
        let start = START_MS + 3_600_000;
        let mut expected = Vec::new();
        for (now, is_told) in [
            (start, true),
            (start + 5_000, false),
            (start + 11_000, true),
            // The clock was set back.
            (start - 60_000, true),
            (start - 55_000, false),
            (start - 49_000, true),
        ] {
            rig.clock.set(now);
            rig.port.types("session-1", "a").await;
            if is_told {
                expected.push(told(now));
            }
            assert_eq!(rig.of("userInput"), expected);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn text_the_app_types_for_the_user_counts_as_theirs() {
    on_local_set(async {
        let rig = rig();
        rig.spawn(json!({})).await;
        rig.command(enqueue("dictated words", "user")).await;
        assert_eq!(rig.of("userInput").len(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_new_port_of_a_window_closes_the_one_before_and_outlives_its_end() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.show(&["session-1"]).await;
        let reloaded = FakePort::default();
        rig.handle.attach_renderer_port(WINDOW, reloaded.host_end());
        settle().await;
        assert!(rig.port.is_closed() && !reloaded.is_closed());
        rig.port.disconnects().await;
        rig.feed(&terminal, "to the reloaded page").await;
        flush().await;
        assert_eq!(reloaded.received().len(), 1);
        assert_eq!(rig.port.received(), [Value::Null; 0]);
    })
    .await;
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// From a window, from the app through the queue, and from the app directly, with no wait between them.
    #[test]
    fn a_terminal_gets_what_is_typed_in_the_order_it_was_said(ways in prop::collection::vec(0..3, 1..40)) {
        let test = on_local_set(async {
            let rig = rig();
            let terminal = rig.spawn(json!({})).await;
            let mut said = String::new();
            for (index, way) in ways.into_iter().enumerate() {
                let data = format!("{index};");
                said.push_str(&data);
                let command = match way {
                    0 => {
                        let typed = object(json!({ "type": "write", "sessionId": "session-1", "data": data }));
                        let listener = lock(&rig.port.listener);
                        listener.as_ref().unwrap()(PortInput::Message(PortMessage(typed)));
                        continue;
                    }
                    1 => enqueue(&data, "system"),
                    _ => json!({ "type": "write", "ptyId": 1, "data": data }),
                };
                rig.handle.handle_command(PtyCommand(object(command)));
            }
            after(1_000).await;
            assert_eq!(terminal.written().concat(), said);
        });
        paused_runtime().block_on(test);
    }
}

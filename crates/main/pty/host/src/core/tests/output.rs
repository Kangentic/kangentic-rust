//! Output on its way to the windows, the app and the detectors of an agent.

use std::cell::RefCell;

use kangentic_shared_types::{ProgramStatusFacts, SessionUsagePatch};
use regex::Regex;

use super::super::agent::{OutputActivity, StreamParser, StreamTelemetry, TerminalAgent};
use super::*;
use crate::spawn::testing::on_local_set;

/// An agent that reads off its output whatever a test wants.
#[derive(Default)]
struct Agent {
    prints_id: bool,
    facts: Option<Rc<RefCell<ProgramStatusFacts>>>,
    is_read_for_activity: bool,
}

struct Facts {
    told: Rc<RefCell<ProgramStatusFacts>>,
    now: ProgramStatusFacts,
}

impl StreamParser for Facts {
    fn parse_telemetry(&mut self, data: &str) -> StreamTelemetry {
        self.now = *self.told.borrow();
        StreamTelemetry {
            usage: data.contains("usage").then(SessionUsagePatch::default),
            events: Vec::new(),
        }
    }

    fn status_facts(&self) -> Option<&ProgramStatusFacts> {
        Some(&self.now)
    }
}

struct Prompt;

impl OutputActivity for Prompt {
    fn detects_idle(&self, data: &str) -> bool {
        data.contains("prompt>")
    }
}

impl TerminalAgent for Agent {
    fn detects_first_output(&self, _data: &str) -> bool {
        false
    }

    fn prints_session_id(&self) -> bool {
        self.prints_id
    }

    fn session_id_from_output(&self, text: &str) -> Option<String> {
        let id = Regex::new(r"id=([A-Za-z0-9_-]+)").unwrap();
        Some(id.captures(text)?[1].to_owned())
    }

    fn stream_parser(&self) -> Option<Box<dyn StreamParser>> {
        let told = Rc::clone(self.facts.as_ref()?);
        let now = *told.borrow();
        Some(Box::new(Facts { told, now }))
    }

    fn output_activity(&self) -> Option<Rc<dyn OutputActivity>> {
        self.is_read_for_activity.then(|| Rc::new(Prompt) as Rc<_>)
    }
}

fn rig_of(agent: Agent, coalesce_ms: u64) -> Rig {
    rig_with(Setup {
        agent: Some(Rc::new(agent)),
        coalesce_ms,
        ..Setup::default()
    })
}

#[tokio::test(start_paused = true)]
async fn output_goes_to_the_windows_that_show_it_and_to_the_app_while_it_is_tapped() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "unwatched").await;
        flush().await;
        assert_eq!((rig.of("data").len(), rig.of("tap").len()), (0, 0));

        rig.show(&["session-1"]).await;
        rig.feed(&terminal, "focused").await;
        flush().await;
        let shown = json!({ "type": "data", "sessionId": "session-1", "data": "focused" });
        assert_eq!(rig.of("data"), [shown]);

        rig.show(&[]).await;
        rig.command(json!({ "type": "setTapped", "sessionIds": ["session-1"] }))
            .await;
        rig.feed(&terminal, "tapped").await;
        flush().await;
        let tapped =
            json!({ "type": "tap", "sessionId": "session-1", "data": "tapped", "endOffset": 22 });
        assert_eq!(rig.of("tap"), [tapped]);
        assert_eq!(rig.of("data").len(), 1);
    })
    .await;
}

fn facts(value: Value) -> ProgramStatusFacts {
    serde_json::from_value(value).unwrap()
}

#[tokio::test(start_paused = true)]
async fn what_the_status_records_say_is_told_when_it_changes_and_never_as_telemetry() {
    on_local_set(async {
        let [nothing, working] = [
            json!({ "working": "no_records", "lastScreen": "unknown" }),
            json!({ "working": "yes", "lastScreen": "working" }),
        ];
        let told = Rc::new(RefCell::new(facts(nothing.clone())));
        let agent = Agent {
            facts: Some(Rc::clone(&told)),
            ..Agent::default()
        };
        let rig = rig_of(agent, 0);
        let terminal = rig.spawn(json!({ "agentName": "fake" })).await;
        rig.feed(&terminal, "first chunk").await;
        rig.feed(&terminal, "second chunk").await;
        *told.borrow_mut() = facts(working.clone());
        rig.feed(&terminal, "third chunk").await;
        rig.feed(&terminal, "fourth chunk").await;
        let status =
            |facts| json!({ "type": "programStatus", "sessionId": "session-1", "facts": facts });
        assert_eq!(rig.of("programStatus"), [status(nothing), status(working)]);
        assert_eq!(rig.of("streamTelemetry"), [Value::Null; 0]);
        rig.feed(&terminal, "usage").await;
        let telemetry = object(rig.of("streamTelemetry").remove(0));
        assert_eq!(
            telemetry.keys().collect::<Vec<_>>(),
            ["type", "sessionId", "usage"]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_change_of_the_paste_mode_is_told_once() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        for text in ["plain", "\x1b[?2004h", "more while it is on", "\x1b[?2004l"] {
            rig.feed(&terminal, text).await;
            flush().await;
        }
        let told =
            |bracketed| json!({ "type": "pasteMode", "sessionId": "session-1", "bracketed": bracketed });
        assert_eq!(rig.of("pasteMode"), [told(true), told(false)]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn resetting_a_terminal_clears_its_modes_in_the_windows_and_types_nothing() {
    let paste_off = Regex::new(r"\x1b\[\?[\d;]*2004l").unwrap();
    on_local_set(async {
        for keeps_input_modes in [false, true] {
            let rig = rig();
            let terminal = rig.spawn(json!({})).await;
            rig.show(&["session-1"]).await;
            rig.feed(&terminal, "\x1b[?1049h\x1b[?2004h").await;
            flush().await;
            assert!(!rig.shown().contains("\x1b[?1049l"));
            for session_id in ["session-1", "no-such-session"] {
                rig.command(json!({
                    "type": "resetTerminalModes", "sessionId": session_id, "keepInputModes": keeps_input_modes,
                }))
                .await;
            }
            flush().await;
            let shown = rig.shown();
            assert_eq!(shown.contains("\x1b[?1049l"), !keeps_input_modes);
            assert_eq!(paste_off.is_match(&shown), !keeps_input_modes);
            assert!(!keeps_input_modes || shown.contains("\x1b[?7h"));
            assert_eq!(terminal.called(), [""; 0]);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_to_input_is_shown_at_once_and_only_for_the_session_that_was_typed_into() {
    on_local_set(async {
        let rig = rig();
        let first = rig.spawn(json!({})).await;
        let second = rig
            .spawn(json!({ "ptyId": 2, "sessionId": "session-2" }))
            .await;
        let raw = rig.spawn_raw(json!({})).await;
        rig.show(&["session-1", "session-2"]).await;
        rig.feed(&first, "\x1b[?1049h").await;
        rig.feed(&second, "\x1b[?1049h").await;
        flush().await;
        rig.forget_events();

        rig.command(json!({ "type": "write", "ptyId": 9, "data": "probe input" }))
            .await;
        rig.command(json!({ "type": "write", "ptyId": 2, "data": "x" }))
            .await;
        assert_eq!(raw.written(), ["probe input"]);
        assert_eq!(second.written(), ["x"]);
        assert_eq!(first.written(), [""; 0]);
        first.print("nobody typed here");
        second.print("the answer to the key");
        after(1).await;
        let answer =
            json!({ "type": "data", "sessionId": "session-2", "data": "the answer to the key" });
        assert_eq!(rig.of("data"), [answer]);
        flush().await;
        assert_eq!(rig.of("data")[1]["sessionId"], "session-1");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_echo_of_a_key_does_not_wait_behind_a_session_that_prints_all_the_time() {
    on_local_set(async {
        let rig = rig();
        let typed = rig.spawn(json!({})).await;
        let flood = rig
            .spawn(json!({ "ptyId": 2, "sessionId": "session-2" }))
            .await;
        rig.show(&["session-1", "session-2"]).await;
        rig.feed(&typed, "\x1b[?1049h").await;
        flush().await;
        rig.forget_events();
        let line = "build output ".repeat(300);
        for _ in 0..200 {
            flood.print(&line);
        }
        rig.command(json!({ "type": "write", "ptyId": 1, "data": "x" }))
            .await;
        typed.print("x");
        after(1).await;
        let echo = json!({ "type": "data", "sessionId": "session-1", "data": "x" });
        assert!(rig.of("data").contains(&echo));
    })
    .await;
}

fn seen(chunks: u64) -> Value {
    json!({ "type": "outputSeen", "sessionId": "session-1", "chunks": chunks })
}

#[tokio::test(start_paused = true)]
async fn output_is_told_at_once_and_then_once_for_each_window() {
    on_local_set(async {
        let rig = rig_of(Agent::default(), 250);
        let terminal = rig.spawn(json!({})).await;
        for chunk in 0..10 {
            rig.feed(&terminal, &format!("chunk {chunk}")).await;
        }
        assert_eq!(rig.of("outputSeen"), [seen(1)]);
        after(250).await;
        assert_eq!(rig.of("outputSeen"), [seen(1), seen(9)]);

        let each = rig_of(Agent::default(), 0);
        let terminal = each.spawn(json!({})).await;
        each.feed(&terminal, "a").await;
        each.feed(&terminal, "b").await;
        assert_eq!(each.of("outputSeen"), [seen(1), seen(1)]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_removed_session_tells_nothing_though_its_terminal_still_runs() {
    on_local_set(async {
        let rig = rig_of(Agent::default(), 250);
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "before").await;
        rig.feed(&terminal, "counted for the end of the window")
            .await;
        rig.command(json!({ "type": "removeSession", "sessionId": "session-1" }))
            .await;
        rig.feed(&terminal, "after").await;
        after(250).await;
        assert_eq!(rig.of("outputSeen"), [seen(1)]);
        assert!(rig.core.coalesced.borrow().is_empty());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn activity_is_told_at_the_start_of_a_window_and_again_when_it_went_on() {
    on_local_set(async {
        let agent = Agent {
            is_read_for_activity: true,
            ..Agent::default()
        };
        let rig = rig_of(agent, 250);
        let terminal = rig.spawn(json!({ "agentName": "fake" })).await;
        rig.feed(&terminal, "first line").await;
        rig.feed(&terminal, "second line").await;
        rig.feed(&terminal, "third line").await;
        assert_eq!(rig.of("ptyData").len(), 1);
        after(250).await;
        assert_eq!(rig.of("ptyData").len(), 2);

        // An idle prompt ends the window first.
        rig.forget_events();
        rig.feed(&terminal, "a fourth line").await;
        rig.feed(&terminal, "a fifth line").await;
        rig.feed(&terminal, "prompt>").await;
        assert_eq!(
            rig.kinds(),
            ["outputSeen", "ptyData", "outputSeen", "ptyData", "ptyIdle"]
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_an_idle_agent_redraws_after_a_resize_is_no_activity() {
    on_local_set(async {
        let agent = Agent {
            is_read_for_activity: true,
            ..Agent::default()
        };
        let rig = rig_of(agent, 0);
        let terminal = rig.spawn(json!({ "agentName": "fake" })).await;
        rig.feed(&terminal, "first line").await;
        assert_eq!(rig.of("ptyData").len(), 1);
        rig.command(json!({ "type": "setActivity", "sessionId": "session-1", "activity": "idle" }))
            .await;
        rig.command(json!({ "type": "markResized", "sessionId": "session-1" }))
            .await;
        rig.feed(&terminal, "a redrawn line").await;
        assert_eq!(rig.of("ptyData").len(), 1);
        after(60_000).await;
        rig.feed(&terminal, "a new line").await;
        assert_eq!(rig.of("ptyData").len(), 2);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_agents_own_session_id_is_looked_for_until_it_is_known() {
    on_local_set(async {
        let prints_id = || Agent {
            prints_id: true,
            ..Agent::default()
        };
        let rig = rig_of(prints_id(), 0);
        let terminal = rig.spawn(json!({ "agentName": "fake" })).await;
        rig.feed(&terminal, "id=first-id\n").await;
        rig.feed(&terminal, "id=second-id\n").await;
        let found =
            json!({ "type": "agentSessionId", "sessionId": "session-1", "capturedId": "first-id" });
        assert_eq!(rig.of("agentSessionId"), [found]);

        let known = rig_of(prints_id(), 0);
        let terminal = known.spawn(json!({ "agentSessionIdKnown": true })).await;
        known.feed(&terminal, "id=first-id\n").await;
        let other = known
            .spawn(json!({ "ptyId": 2, "sessionId": "session-2" }))
            .await;
        known
            .command(json!({ "type": "setAgentSessionIdKnown", "sessionId": "session-2" }))
            .await;
        known.feed(&other, "id=second-id\n").await;
        assert_eq!(known.of("agentSessionId"), [Value::Null; 0]);
    })
    .await;
}

/// Else a later resume opens the conversation that the prompt only told about.
#[tokio::test(start_paused = true)]
async fn an_id_that_was_sent_to_the_agent_is_not_taken_for_its_own() {
    on_local_set(async {
        let rig = || {
            let agent = Agent {
                prints_id: true,
                ..Agent::default()
            };
            rig_of(agent, 0)
        };
        let found = |id: &str| json!({ "type": "agentSessionId", "sessionId": "session-1", "capturedId": id });
        let none = [Value::Null; 0];

        // In the command that starts it.
        let started = rig();
        let sent = json!({ "agentName": "fake", "quotedSessionIds": ["earlier-run-0001"] });
        let terminal = started.spawn(sent).await;
        started.feed(&terminal, "$ agent 'see id=earlier-").await;
        started.feed(&terminal, "run-0001 '\r\n").await;
        assert_eq!(started.of("agentSessionId"), none);
        // And in what is written later, beside the first ones.
        let write = json!({ "type": "write", "ptyId": 1, "data": "x", "quotedSessionIds": ["earlier-run-0002"] });
        started.command(write).await;
        started
            .feed(&terminal, "id=earlier-run-0002 id=earlier-run-0001 \r\n")
            .await;
        assert_eq!(started.of("agentSessionId"), none);
        started.feed(&terminal, "id=own-run-00000003\r\n").await;
        assert_eq!(started.of("agentSessionId"), [found("own-run-00000003")]);

        // A message that waits behind others, also when the user's input is shut by then.
        for is_sealed in [false, true] {
            let messaged = rig();
            let terminal = messaged.spawn(json!({ "agentName": "fake" })).await;
            if is_sealed {
                messaged
                    .command(json!({ "type": "sealUserInput", "ptyId": 1 }))
                    .await;
            }
            let message = json!({
                "type": "enqueueWrite", "ptyId": 1, "data": "see id=earlier-run-0001", "origin": "system",
                "quotedSessionIds": ["earlier-run-0001"],
            });
            messaged.command(message).await;
            messaged
                .feed(&terminal, "see id=earlier-run-0001 \r\n")
                .await;
            assert_eq!(messaged.of("agentSessionId"), none, "sealed: {is_sealed}");
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn that_the_agent_is_on_the_screen_is_told_once_for_each_start_with_an_agent() {
    on_local_set(async {
        async fn hand_off(rig: &Rig, terminal: &FakeTerminal) {
            for chunk in [
                "PS C:\\Users\\dev> clear; agent\r\n",
                "\x1b[3J",
                "AGENT READY\r\n",
                "more",
            ] {
                rig.feed(terminal, chunk).await;
                flush().await;
            }
        }
        let rig = rig();
        let shell = rig.spawn(json!({})).await;
        hand_off(&rig, &shell).await;
        assert_eq!(rig.of("agentOutput"), [Value::Null; 0]);

        for (pty_id, told) in [(2, 1), (3, 2)] {
            let agent = json!({ "ptyId": pty_id, "sessionId": "session-2", "agentName": "fake" });
            let terminal = rig.spawn(agent).await;
            hand_off(&rig, &terminal).await;
            assert_eq!(rig.of("agentOutput").len(), told);
            rig.exit(&terminal, 0).await;
            rig.command(json!({ "type": "removeSession", "sessionId": "session-2" }))
                .await;
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_seed_frame_says_what_output_it_covers() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "hello ").await;
        rig.feed(&terminal, "world").await;
        let ask = |changes| {
            merged(
                json!({ "sessionId": "session-1", "settle": false }),
                changes,
            )
        };
        let seed = rig.answer("getSeedFrame", ask(json!({}))).await;
        assert_eq!(seed["barrierOffset"], 11);
        assert!(text(&seed["frame"]).contains("hello world"));
        assert_eq!(seed["settleMs"], 0);

        let rows: Vec<String> = (1..=100).map(|row| format!("\r\nrow-{row:03}")).collect();
        rig.feed(&terminal, &rows.concat()).await;
        let full = rig.answer("getSerializedFrame", ask(json!({}))).await;
        assert!(text(&full).contains("row-001"));
        let alone = rig
            .answer("getSeedFrame", ask(json!({ "scrollbackLines": 0 })))
            .await;
        let alone = text(&alone["frame"]);
        assert!(
            !alone.contains("row-070") && alone.contains("row-071") && alone.contains("row-100")
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_seed_frame_can_wait_for_the_program_to_redraw_after_a_resize() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let old_frame = "\x1b[?1049h\x1b[2Jold frame at 120 cols";
        rig.feed(&terminal, old_frame).await;
        after(15).await;
        rig.command(
            json!({ "type": "resizeBuffer", "sessionId": "session-1", "cols": 190, "rows": 30 }),
        )
        .await;
        let seed = rig.handle.handle_request(
            "getSeedFrame",
            json!({ "sessionId": "session-1", "settle": true }),
        );
        settle().await;
        after(30).await;
        let repaint = "\x1b[2Jrepaint at 190 cols";
        rig.feed(&terminal, repaint).await;
        let seed = seed.await.unwrap().unwrap();
        assert!(text(&seed["frame"]).contains("repaint at 190 cols"));
        assert_eq!(seed["barrierOffset"], old_frame.len() + repaint.len());
        assert!(units(&seed["settleMs"]) >= 30);
        assert!(rig.core.settles.borrow().is_empty());
    })
    .await;
}

/// A window that asks to wait for a redraw is not held up when no new size is on its way.
#[tokio::test(start_paused = true)]
async fn a_seed_frame_with_no_redraw_to_wait_for_comes_at_once() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "at rest").await;
        after(100).await;
        let ask = json!({ "sessionId": "session-1", "settle": true });
        let seed = rig.answer("getSeedFrame", ask).await;
        assert_eq!(seed["settleMs"], 0);
        assert!(rig.core.settles.borrow().is_empty());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_tail_of_the_scrollback_never_starts_in_the_middle_of_a_character() {
    on_local_set(async {
        let rig = rig();
        let init = |id, scrollback| json!({ "type": "initSession", "sessionId": id, "scrollback": scrollback, "cols": 120 });
        rig.command(init("plain", "abcdefghij")).await;
        rig.command(init("emoji", "ab\u{1F600}cd")).await;
        for (session_id, tail_chars, tail) in [
            ("plain", json!(4), "ghij"),
            ("plain", json!(1), "j"),
            ("plain", json!(10), "abcdefghij"),
            ("plain", json!(500), "abcdefghij"),
            ("plain", json!(0), ""),
            ("plain", json!(-1), "abcdefghij"),
            ("plain", json!(1.5), "abcdefghij"),
            ("plain", json!(null), "abcdefghij"),
            ("emoji", json!(3), "cd"),
            ("emoji", json!(4), "\u{1F600}cd"),
        ] {
            let ask = json!({ "sessionId": session_id, "tailChars": tail_chars });
            let answer = rig.answer("getRawScrollback", ask).await;
            assert_eq!(answer, tail, "{session_id} {tail_chars}");
        }
        assert_eq!(rig.raw_scrollback("plain").await, "abcdefghij");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_last_lines_of_a_session_can_be_peeked_at() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "one\r\ntwo\r\nthree\r\nfour\r\nfive\r\n")
            .await;
        let peek = rig
            .answer("getOutputPeek", json!({ "sessionId": "session-1" }))
            .await;
        assert_eq!(peek, json!(["two", "three", "four", "five"]));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn requests_only_a_development_host_answers_are_refused() {
    on_local_set(async {
        let rig = rig();
        for (method, params) in [
            ("devArmRoundTripProbe", json!({ "durationMs": 1000 })),
            ("devReadRoundTripProbe", json!({})),
            ("devLagReport", json!({})),
        ] {
            let refused = rig.ask(method, params).await.unwrap_err();
            assert_eq!(refused.message, format!("{method} is dev-only"));
        }
        let unknown = rig.ask("noSuchMethod", json!({})).await.unwrap_err();
        assert_eq!(unknown.message, "unknown pty host method: noSuchMethod");
        assert_eq!(rig.answer("ping", json!({})).await, "pong");
    })
    .await;
}

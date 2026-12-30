//! What a program asks its terminal, where the console leaves the answer to the host. The original has no such console.

use super::*;
use crate::spawn::testing::on_local_set;

/// As the newer console sends it at a start, with an agent's own questions behind it.
const PRINTED: &str = "PS> \x1b[6nok\x1b[?2026$p\x1b]11;?\x07\x1b[>0q\x1b[c!";
const SHOWN: &str = "PS> ok\x1b[>0q!";
/// The color has none, and the name is not taken out.
const ANSWERS: [&str; 3] = ["\x1b[1;5R", "\x1b[?2026;2$y", "\x1b[?1;2c"];

#[tokio::test(start_paused = true)]
async fn a_program_gets_the_same_answers_whether_a_window_shows_it_or_not() {
    on_local_set(async {
        for is_shown in [false, true] {
            let rig = rig();
            rig.terminals.ask_the_host.set(true);
            let terminal = rig.spawn(json!({})).await;
            if is_shown {
                rig.show(&["session-1"]).await;
            }
            rig.feed(&terminal, PRINTED).await;
            flush().await;
            assert_eq!(terminal.written(), ANSWERS, "shown: {is_shown}");
            if is_shown {
                assert_eq!(rig.shown(), SHOWN);
            }
            // Nobody typed.
            assert_eq!(rig.of("userInput"), [""; 0]);
            assert_eq!(rig.of("promptDraft"), [""; 0]);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn where_the_console_or_a_window_answers_the_host_changes_nothing() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        let raw = rig.spawn_raw(json!({})).await;
        rig.show(&["session-1"]).await;
        rig.feed(&terminal, PRINTED).await;
        rig.feed(&raw, PRINTED).await;
        flush().await;
        assert_eq!(rig.shown(), PRINTED);
        assert_eq!(rig.of("rawData")[0]["data"], PRINTED);
        assert_eq!(
            (terminal.written(), raw.written()),
            (Vec::new(), Vec::new())
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_terminal_that_is_no_session_is_answered_too() {
    on_local_set(async {
        let rig = rig();
        rig.terminals.ask_the_host.set(true);
        let raw = rig.spawn_raw(json!({})).await;
        rig.feed(&raw, PRINTED).await;
        assert_eq!(raw.written(), ANSWERS);
        let told: Vec<Value> = rig
            .of("rawData")
            .iter()
            .map(|event| event["data"].clone())
            .collect();
        assert_eq!(told, ["PS> ", "ok", "\x1b[>0q", "!"]);
    })
    .await;
}

/// The cursor of a new console is at its top, whatever the window still shows of the session before.
#[tokio::test(start_paused = true)]
async fn a_session_that_goes_on_is_answered_from_its_own_output() {
    on_local_set(async {
        let rig = rig();
        rig.terminals.ask_the_host.set(true);
        let first = rig.spawn(json!({})).await;
        rig.feed(&first, "one\r\ntwo\r\nthree\x1b[?2004h\x1b[?1049h")
            .await;
        rig.exit(&first, 0).await;
        let next =
            json!({ "ptyId": 2, "sessionId": "session-2", "carryoverFromSessionId": "session-1" });
        let terminal = rig.spawn(next).await;
        rig.feed(&terminal, "ok\x1b[6n\x1b[?2004$p\x1b[?1049$p")
            .await;
        let answers = ["\x1b[1;3R", "\x1b[?2004;2$y", "\x1b[?1049;2$y"];
        assert_eq!(terminal.written(), answers);
        assert!(rig.raw_scrollback("session-2").await.contains("three"));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_answer_is_where_the_cursor_is_after_a_new_size() {
    on_local_set(async {
        let rig = rig();
        rig.terminals.ask_the_host.set(true);
        let raw = rig.spawn_raw(json!({ "cols": 20, "rows": 5 })).await;
        rig.feed(&raw, "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\x1b[6n")
            .await;
        rig.command(json!({ "type": "resizePty", "ptyId": 9, "cols": 20, "rows": 3 }))
            .await;
        rig.feed(&raw, "\x1b[6n").await;
        assert_eq!(raw.written(), ["\x1b[5;2R", "\x1b[3;2R"]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_beginning_of_a_question_is_shown_when_its_program_ends() {
    on_local_set(async {
        let rig = rig();
        rig.terminals.ask_the_host.set(true);
        let terminal = rig.spawn(json!({})).await;
        rig.show(&["session-1"]).await;
        rig.feed(&terminal, "end\x1b[").await;
        flush().await;
        assert_eq!(rig.shown(), "end");
        rig.exit(&terminal, 0).await;
        after(1_100).await;
        assert_eq!(rig.shown(), "end\x1b[");
        assert_eq!(terminal.written(), [""; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_beginning_of_a_question_of_a_terminal_that_is_no_session_is_told_too() {
    on_local_set(async {
        let rig = rig();
        rig.terminals.ask_the_host.set(true);
        let raw = rig.spawn_raw(json!({})).await;
        rig.feed(&raw, "end\x1b[").await;
        rig.exit(&raw, 0).await;
        after(1_100).await;
        let told: Vec<String> = rig
            .of("rawData")
            .iter()
            .map(|event| text(&event["data"]))
            .collect();
        assert_eq!(told.concat(), "end\x1b[");
        assert_eq!(rig.kinds().last().unwrap(), "rawExit");
    })
    .await;
}

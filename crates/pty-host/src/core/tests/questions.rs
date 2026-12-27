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
        assert_eq!((terminal.written(), raw.written()), (Vec::new(), Vec::new()));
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

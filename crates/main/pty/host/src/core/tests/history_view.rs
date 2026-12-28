//! The find bar's history view through the core: what an agent writes out for it is shown and nothing else.

use super::super::agent::{HistoryView, TerminalAgent};
use super::*;
use crate::spawn::testing::on_local_set;

const TOGGLE: &str = "\x0f";
const PROMPT_FRAME: &str = "\x1b[2J\x1b[H* The last answer\r\n> \r\n  ? for shortcuts";
const TRANSCRIPT_FRAME: &str = "\x1b[2J\x1b[H* The last answer\r\n  Showing detailed transcript";
const WRITTEN_OUT: &str = "\x1b[?1049l\x1b[2J\x1b[3J\x1b[Hconversation line one\r\nconversation line two\r\n  \
                           Showing detailed transcript";

struct View;

impl HistoryView for View {
    fn toggle_keys(&self) -> &str {
        TOGGLE
    }

    fn write_out_keys(&self) -> &str {
        "["
    }

    fn is_showing(&self, screen_rows: &[String]) -> bool {
        let is_footer = |row: &String| row.contains("Showing detailed transcript");
        screen_rows.iter().any(is_footer)
    }
}

struct Agent;

impl TerminalAgent for Agent {
    fn detects_first_output(&self, _data: &str) -> bool {
        false
    }

    fn history_view(&self) -> Option<Rc<dyn HistoryView>> {
        Some(Rc::new(View))
    }
}

/// Makes a terminal answer the keys as Claude Code does. With a delay it goes back to its prompt before it writes
/// out.
fn play_agent(terminal: &Rc<FakeTerminal>, write_out_delay_ms: u64) {
    #[derive(Clone, Copy, PartialEq)]
    enum Showing {
        Prompt,
        Transcript,
        WrittenOut,
    }
    let showing = Cell::new(Showing::Prompt);
    let screen = Rc::downgrade(terminal);
    let print_after = move |milliseconds: u64, text: String| {
        let screen = screen.clone();
        tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(milliseconds)).await;
            if let Some(screen) = screen.upgrade() {
                screen.print(&text);
            }
        });
    };
    *terminal.on_write.borrow_mut() = Some(Box::new(move |keys| match (keys, showing.get()) {
        (TOGGLE, Showing::Prompt) => {
            showing.set(Showing::Transcript);
            print_after(0, TRANSCRIPT_FRAME.to_owned());
        }
        (TOGGLE, before) => {
            showing.set(Showing::Prompt);
            let enter = if before == Showing::WrittenOut {
                "\x1b[?1049h"
            } else {
                ""
            };
            print_after(0, format!("{enter}{PROMPT_FRAME}"));
        }
        ("[", Showing::Transcript) => {
            showing.set(Showing::WrittenOut);
            if write_out_delay_ms > 0 {
                print_after(0, PROMPT_FRAME.to_owned());
            }
            print_after(write_out_delay_ms, WRITTEN_OUT.to_owned());
        }
        _ => {}
    }));
}

async fn agent_rig(write_out_delay_ms: u64) -> (Rig, Rc<FakeTerminal>) {
    let rig = rig_with(Setup {
        agent: Some(Rc::new(Agent)),
        ..Setup::default()
    });
    let terminal = rig.spawn(json!({ "agentName": "claude" })).await;
    play_agent(&terminal, write_out_delay_ms);
    rig.show(&["session-1"]).await;
    rig.feed(&terminal, &format!("\x1b[?1049h{PROMPT_FRAME}"))
        .await;
    flush().await;
    (rig, terminal)
}

async fn open(rig: &Rig) -> Value {
    rig.answer("openHistoryView", json!({ "sessionId": "session-1" }))
        .await
}

async fn opened() -> (Rig, Rc<FakeTerminal>) {
    let (rig, terminal) = agent_rig(0).await;
    assert_eq!(open(&rig).await, "opened");
    (rig, terminal)
}

fn is_active(rig: &Rig) -> bool {
    rig.core.history_views.is_active("session-1")
}

const CLOSE: fn() -> Value = || json!({ "type": "closeHistoryView", "sessionId": "session-1" });

#[tokio::test(start_paused = true)]
async fn a_view_is_shown_and_kept_out_of_the_transcript_and_the_activity() {
    on_local_set(async {
        let (rig, terminal) = opened().await;
        assert_eq!(terminal.written(), [TOGGLE, "["]);
        flush().await;
        assert!(rig.shown().contains("conversation line two"));
        let seen = rig.of("outputSeen").len();
        rig.feed(&terminal, "more of the conversation line\r\n")
            .await;
        assert_eq!(rig.of("outputSeen").len(), seen);
        assert_eq!(rig.of("agentOutput"), [Value::Null; 0]);

        rig.command(CLOSE()).await;
        assert_eq!(terminal.written(), [TOGGLE, "[", TOGGLE]);
        after(50).await;
        assert!(!is_active(&rig));
        rig.feed(&terminal, "\x1b[?1049lthe agent exited\r\n").await;
        rig.exit(&terminal, 0).await;
        let stored = rig.transcripts.text();
        assert!(stored.contains("the agent exited") && !stored.contains("conversation line"));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_agent_without_a_view_is_typed_nothing() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.feed(&terminal, "\x1b[?1049h").await;
        assert_eq!(open(&rig).await, "unsupported");
        assert_eq!(terminal.called(), [""; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_sealed_terminal_opens_no_view() {
    on_local_set(async {
        let (rig, terminal) = agent_rig(0).await;
        rig.command(json!({ "type": "sealUserInput", "ptyId": 1 }))
            .await;
        assert_eq!(open(&rig).await, "not-running");
        assert_eq!(terminal.written(), [""; 0]);
        assert!(!is_active(&rig));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_view_ends_with_its_terminal_and_with_the_next_one() {
    on_local_set(async {
        let (rig, terminal) = opened().await;
        assert!(is_active(&rig));
        rig.exit(&terminal, 0).await;
        assert!(!is_active(&rig));

        let (rig, _terminal) = opened().await;
        let next = rig
            .spawn(json!({ "ptyId": 2, "agentName": "claude" }))
            .await;
        assert!(!is_active(&rig));
        let seen = rig.of("outputSeen").len();
        rig.feed(&next, "\x1b[?1049loutput of the new agent\r\n")
            .await;
        rig.exit(&next, 0).await;
        assert!(rig.of("outputSeen").len() > seen);
        assert!(rig.transcripts.text().contains("output of the new agent"));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_conversation_that_comes_after_the_opening_gave_up_is_no_output_either() {
    on_local_set(async {
        let (rig, terminal) = agent_rig(6_000).await;
        let seen = rig.of("outputSeen").len();
        assert_eq!(open(&rig).await, "did-not-open");
        assert!(is_active(&rig));
        // Long enough for the conversation, and shorter than the view is waited for.
        after(1_500).await;
        assert!(rig.shown().contains("conversation line two"));
        assert_eq!(rig.of("outputSeen").len(), seen);
        assert_eq!(terminal.written(), [TOGGLE, "[", TOGGLE]);
        after(50).await;
        assert!(!is_active(&rig));
        rig.feed(&terminal, "\x1b[?1049lordinary output\r\n").await;
        rig.exit(&terminal, 0).await;
        let stored = rig.transcripts.text();
        assert!(stored.contains("ordinary output") && !stored.contains("conversation line"));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_view_closes_once_no_window_that_showed_it_is_left() {
    on_local_set(async {
        let (rig, terminal) = opened().await;
        rig.show(&[]).await;
        assert_eq!(terminal.written(), [TOGGLE, "["]);
        assert!(is_active(&rig));
        rig.show(&["session-1"]).await;
        let forget = || json!({ "type": "forgetRenderer", "rendererId": WINDOW });
        let other =
            |ids: Value| json!({ "type": "setRendererFocus", "rendererId": 2, "sessionIds": ids });
        rig.command(other(json!(["session-1"]))).await;
        rig.command(forget()).await;
        assert_eq!(terminal.written(), [TOGGLE, "["]);

        rig.command(json!({ "type": "forgetRenderer", "rendererId": 2 }))
            .await;
        assert_eq!(terminal.written(), [TOGGLE, "[", TOGGLE]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_on_the_screen_only_by_output_after_the_view() {
    on_local_set(async {
        let (rig, terminal) = opened().await;
        flush().await;
        assert_eq!(rig.of("agentOutput").len(), 0);
        rig.command(CLOSE()).await;
        after(50).await;
        for chunk in ["\x1b[3J", "AGENT TEXT\r\n"] {
            rig.feed(&terminal, chunk).await;
            flush().await;
        }
        assert_eq!(rig.of("agentOutput").len(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_chunk_in_which_the_agent_comes_back_still_belongs_to_the_view() {
    on_local_set(async {
        let (rig, terminal) = opened().await;
        // The agent answers the key only as this test plays it.
        *terminal.on_write.borrow_mut() = None;
        rig.command(CLOSE()).await;
        let seen = rig.of("outputSeen").len();
        let back = format!("conversation tail\r\n\x1b[?1049h{PROMPT_FRAME}");
        rig.feed(&terminal, &back).await;
        assert!(!is_active(&rig));
        assert_eq!(rig.of("outputSeen").len(), seen);
        rig.feed(&terminal, "\x1b[?1049lthe next chunk\r\n").await;
        assert_eq!(rig.of("outputSeen").len(), seen + 1);
        rig.exit(&terminal, 0).await;
        let stored = rig.transcripts.text();
        assert!(stored.contains("the next chunk") && !stored.contains("conversation tail"));
    })
    .await;
}

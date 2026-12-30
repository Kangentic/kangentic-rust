//! Programs that print faster than anybody reads.
//!
//! A made-up terminal has room for everything it prints, so a program that is held up shows as output that stays
//! unread.

use kangentic_pty_output::buffer::backpressure::{
    BACKPRESSURE_HIGH_WATER, BACKPRESSURE_LOW_WATER, PENDING_HIGH_WATER, PENDING_LOW_WATER,
    STALE_PAUSE_CHECK_MS,
};

use super::*;
use crate::spawn::testing::on_local_set;
use crate::test_log::Log;

const READ: usize = 64 * 1024;
const MEGABYTE: usize = 1024 * 1024;
const STALE_PAUSE_MS: u64 = 10_000;

fn read() -> String {
    "x".repeat(READ)
}

async fn shown_session() -> (Rig, Rc<FakeTerminal>) {
    let rig = rig();
    let terminal = rig.spawn(json!({})).await;
    rig.show(&["session-1"]).await;
    (rig, terminal)
}

/// Whether the program is held up.
async fn is_paused(rig: &Rig) -> bool {
    rig.pipeline("session-1").await["paused"] == true
}

/// Prints a megabyte in one go, or less when it is held up, and then waits until it is gathered.
async fn feed_megabyte(rig: &Rig, terminal: &FakeTerminal) {
    for _ in 0..MEGABYTE / READ {
        if !is_paused(rig).await {
            rig.feed(terminal, &read()).await;
        }
    }
    flush().await;
}

/// Acknowledges what the window got, and forgets it.
async fn acknowledge(rig: &Rig) {
    let delivered = rig.shown().len();
    rig.forget_events();
    rig.port.acknowledges(delivered).await;
}

/// Prints until the program is held up by what waits to be shown.
async fn pile_up(rig: &Rig, terminal: &FakeTerminal) {
    for _ in 0..PENDING_HIGH_WATER / MEGABYTE * 2 {
        feed_megabyte(rig, terminal).await;
        acknowledge(rig).await;
        if is_paused(rig).await {
            return;
        }
    }
    panic!("nothing held the program up");
}

#[tokio::test(start_paused = true)]
async fn a_program_is_held_up_while_too_much_waits_to_be_shown() {
    on_local_set(async {
        let (rig, terminal) = shown_session().await;
        pile_up(&rig, &terminal).await;
        for _ in 0..40 {
            flush().await;
            acknowledge(&rig).await;
            if !is_paused(&rig).await {
                return;
            }
        }
        panic!("the program is still held up");
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_program_nobody_watches_is_never_held_up() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        for _ in 0..PENDING_HIGH_WATER / MEGABYTE * 2 {
            feed_megabyte(&rig, &terminal).await;
            assert!(!is_paused(&rig).await);
        }
        assert_eq!(rig.pipeline("session-1").await["pendingBytes"], 0);
    })
    .await;
}

/// A window that joined the terminal has no port. It holds the program up by itself.
#[tokio::test(start_paused = true)]
async fn a_window_without_a_port_takes_all_that_waits() {
    on_local_set(async {
        let (rig, terminal) = shown_session().await;
        let pending = async |rig: &Rig| units(&rig.pipeline("session-1").await["pendingBytes"]);
        rig.feed(&terminal, &"x".repeat(MEGABYTE)).await;
        after(17).await;
        assert!(pending(&rig).await > 0);
        rig.port.disconnects().await;
        flush().await;
        assert_eq!(pending(&rig).await, 0);
        rig.feed(&terminal, &"x".repeat(MEGABYTE)).await;
        after(17).await;
        assert_eq!(pending(&rig).await, 0);
        assert!(!is_paused(&rig).await);
    })
    .await;
}

/// Each window counts by its own port, and a port may come after the window said what it shows.
#[tokio::test(start_paused = true)]
async fn a_port_takes_slices_only_of_what_its_own_window_shows() {
    on_local_set(async {
        const OTHER_WINDOW: u64 = 2;
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.show(&["session-2"]).await;
        let shows = json!({
            "type": "setRendererFocus", "rendererId": OTHER_WINDOW, "sessionIds": ["session-1"],
        });
        rig.command(shows).await;
        let pending = async |rig: &Rig| units(&rig.pipeline("session-1").await["pendingBytes"]);
        rig.feed(&terminal, &"x".repeat(MEGABYTE)).await;
        after(17).await;
        assert_eq!(pending(&rig).await, 0);
        let port = FakePort::default();
        rig.handle
            .attach_renderer_port(OTHER_WINDOW, port.host_end());
        settle().await;
        rig.feed(&terminal, &"x".repeat(MEGABYTE)).await;
        after(17).await;
        assert!(pending(&rig).await > 0);
        assert!(!port.received().is_empty());
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_tapped_session_is_told_in_slices_too() {
    on_local_set(async {
        let rig = rig();
        let terminal = rig.spawn(json!({})).await;
        rig.command(json!({ "type": "setTapped", "sessionIds": ["session-1"] }))
            .await;
        rig.feed(&terminal, &"x".repeat(MEGABYTE)).await;
        after(17).await;
        let taps = rig.of("tap");
        let tapped: usize = taps.iter().map(|tap| text(&tap["data"]).len()).sum();
        assert!(text(&taps[0]["data"]).len() <= 256 * 1024);
        let pending = units(&rig.pipeline("session-1").await["pendingBytes"]);
        assert!(pending > 0);
        assert_eq!(pending, MEGABYTE - tapped);
        assert_eq!(rig.of("data"), [Value::Null; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_scrollback_takes_what_waits_and_so_lets_the_program_go_on() {
    on_local_set(async {
        let (rig, terminal) = shown_session().await;
        pile_up(&rig, &terminal).await;
        let before = rig.pipeline("session-1").await;
        assert!(units(&before["pendingBytes"]) > PENDING_LOW_WATER);
        assert!(units(&before["inFlightBytes"]) <= BACKPRESSURE_LOW_WATER);
        rig.answer(
            "getScrollback",
            json!({ "sessionId": "session-1", "settle": false }),
        )
        .await;
        let after = rig.pipeline("session-1").await;
        assert_eq!(
            (&after["pendingBytes"], &after["paused"]),
            (&json!(0), &json!(false))
        );
    })
    .await;
}

/// Prints for a window that never says what it got, until the program is held up.
async fn paused_for_nobody() -> (Rig, Rc<FakeTerminal>) {
    let (rig, terminal) = shown_session().await;
    feed_until_paused(&rig, &terminal).await;
    (rig, terminal)
}

async fn feed_until_paused(rig: &Rig, terminal: &FakeTerminal) {
    for _ in 0..BACKPRESSURE_HIGH_WATER / READ * 2 {
        assert!(!is_paused(rig).await);
        rig.feed(terminal, &read()).await;
        flush().await;
        if is_paused(rig).await {
            return;
        }
    }
    panic!("nothing held the program up");
}

#[tokio::test(start_paused = true)]
async fn output_counts_once_a_window_got_it() {
    on_local_set(async {
        let (rig, terminal) = paused_for_nobody().await;
        assert!(units(&rig.pipeline("session-1").await["inFlightBytes"]) >= BACKPRESSURE_HIGH_WATER);
        // Nothing more is read from it.
        let before = rig.raw_scrollback("session-1").await.len();
        rig.feed(&terminal, "unread").await;
        flush().await;
        assert_eq!(rig.raw_scrollback("session-1").await.len(), before);

        // The window is reloading: it is still said to show the session.
        let (rig, terminal) = shown_session().await;
        rig.port.disconnects().await;
        for _ in 0..BACKPRESSURE_HIGH_WATER / READ * 2 {
            rig.feed(&terminal, &read()).await;
            flush().await;
        }
        let pipeline = rig.pipeline("session-1").await;
        let numbers = json!({
            "sessionId": "session-1", "pendingBytes": 0, "scrollbackBytes": pipeline["scrollbackBytes"],
            "paused": false, "inFlightBytes": 0,
        });
        assert_eq!(pipeline, numbers);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_pause_is_looked_at_only_while_there_is_one() {
    on_local_set(async {
        let (rig, terminal) = shown_session().await;
        for _ in 0..4 {
            rig.feed(&terminal, &read()).await;
            flush().await;
        }
        assert!(units(&rig.pipeline("session-1").await["inFlightBytes"]) > 0);
        assert_eq!(rig.core.stale_check_at.get(), None);
        feed_until_paused(&rig, &terminal).await;
        assert!(rig.core.stale_check_at.get().is_some());
        after(STALE_PAUSE_MS + STALE_PAUSE_CHECK_MS * 2).await;
        assert!(!is_paused(&rig).await);
        assert_eq!(rig.core.stale_check_at.get(), None);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_pause_nobody_ends_is_let_go_and_the_next_one_comes_later_until_the_window_answers() {
    on_local_set(async {
        let log = Log::default();
        let _heard = log.hear();
        let (rig, terminal) = paused_for_nobody().await;
        after(STALE_PAUSE_MS - STALE_PAUSE_CHECK_MS).await;
        assert!(is_paused(&rig).await);
        after(STALE_PAUSE_CHECK_MS * 2).await;
        let pipeline = rig.pipeline("session-1").await;
        assert_eq!(
            (&pipeline["paused"], &pipeline["inFlightBytes"]),
            (&json!(false), &json!(0))
        );
        let said = log.about("unacknowledged");
        assert_eq!(said.len(), 1);
        assert!(
            said[0].starts_with("WARN [pty-host] session session- paused with ")
                && said[0].ends_with(
                    "resuming it with a raised high water until a renderer acknowledges again"
                ),
            "{said:?}"
        );
        for _ in 0..BACKPRESSURE_HIGH_WATER / READ * 2 {
            rig.feed(&terminal, &read()).await;
            flush().await;
        }
        assert!(!is_paused(&rig).await);
        rig.port.acknowledges(READ).await;
        rig.feed(&terminal, &read()).await;
        flush().await;
        assert!(is_paused(&rig).await);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_pause_whose_window_answers_or_whose_app_quits_is_kept() {
    on_local_set(async {
        let (rig, _terminal) = paused_for_nobody().await;
        for _ in 0..6 {
            after(STALE_PAUSE_MS / 2).await;
            rig.port.acknowledges(1).await;
        }
        assert!(is_paused(&rig).await);

        let (rig, _terminal) = paused_for_nobody().await;
        rig.command(json!({ "type": "shutdown" })).await;
        assert_eq!(rig.core.stale_check_at.get(), None);
        after(STALE_PAUSE_MS * 2).await;
        assert!(is_paused(&rig).await);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_killed_program_is_read_to_its_end_however_much_waits() {
    on_local_set(async {
        let (rig, terminal) = paused_for_nobody().await;
        rig.command(json!({ "type": "kill", "ptyId": 1 })).await;
        for _ in 0..BACKPRESSURE_HIGH_WATER / READ * 2 {
            rig.feed(&terminal, &read()).await;
            flush().await;
        }
        rig.feed(&terminal, "the last words").await;
        assert!(
            rig.raw_scrollback("session-1")
                .await
                .ends_with("the last words")
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn an_acknowledgement_that_is_no_count_is_left_alone() {
    on_local_set(async {
        let (rig, terminal) = shown_session().await;
        rig.feed(&terminal, &"x".repeat(1_000)).await;
        flush().await;
        let ack = |bytes: Value| json!({ "type": "ack", "sessionId": "session-1", "bytes": bytes });
        for bytes in [json!(-1_000_000), json!(-1e300)] {
            rig.port.send(ack(bytes)).await;
            assert_eq!(rig.pipeline("session-1").await["inFlightBytes"], 1_000);
        }
        rig.port.send(ack(json!(400))).await;
        assert_eq!(rig.pipeline("session-1").await["inFlightBytes"], 600);
        rig.command(json!({ "type": "releaseBackpressure", "sessionIds": ["session-1"] }))
            .await;
        assert_eq!(rig.pipeline("session-1").await["inFlightBytes"], 0);
    })
    .await;
}

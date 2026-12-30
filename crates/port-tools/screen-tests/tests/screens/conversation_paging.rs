//! A long conversation. The page gets its end, and reads the rest as somebody scrolls up, jumps to the start, opens a column, follows a
//! result of the search or drags the scrollbar far. Meanwhile the reader's place stays, and a read that failed says so.
//!
//! The conversation has 200 turns, and the page begins with those from 150 on.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::conversation_viewer::conversations::{
    ask_for, expect_some, highlight, row, scroll_to_turn, seeded,
};
use crate::counted::present;
use crate::expect::{expect, poll, until_it_passes};
use crate::locator::{Area, Find, Locator, Role};
use crate::one_agent::OneAgent;
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Conversation Viewer - history paging > loads one page above the tail as the reader reaches the top, and keeps the reader's row in place",
        reads_above,
    ),
    (
        "Conversation Viewer - history paging > a page that arrives empty at the start takes the loading row away without moving the reader",
        empty_page,
    ),
    (
        "Conversation Viewer - history paging > asks for no second page while one is still being read",
        one_read_at_a_time,
    ),
    (
        "Conversation Viewer - history paging > a search hit in unloaded history loads its page and highlights it, with one lookup",
        result_of_the_search,
    ),
    (
        "Conversation Viewer - history paging > a column tab whose first stay is not loaded loads it and opens there, reading around the stay once",
        opens_a_column,
    ),
    (
        "Conversation Viewer - history paging > a column tab whose timeline the worker could not answer yet asks again soon and still opens at its stay",
        asks_for_the_times_again,
    ),
    (
        "Conversation Viewer - history paging > says when a page failed, and Retry loads it",
        failed_read,
    ),
    (
        "Conversation Viewer - history paging > an edge read the worker was too busy for is asked again after a wait, and shows no failure meanwhile",
        busy_core,
    ),
    (
        "Conversation Viewer - history paging > an edge read answered reset, the source rewritten, drops the loaded pages and returns to the tail",
        rewritten_file,
    ),
    (
        "Conversation Viewer - history paging > Jump to start opens at the first turn, and Jump to latest goes back to the tail",
        jumps,
    ),
    (
        "Conversation Viewer - history paging > a Jump to start taken while a search hit is still being looked up settles the lookup, so the skeleton goes",
        jump_during_a_lookup,
    ),
    (
        "Conversation Viewer - history paging > a Jump to start with the start already loaded settles a lookup the same way, with no new read",
        jump_to_what_is_loaded,
    ),
    (
        "Conversation Viewer - history paging > a Jump to start taken while a column tab still owes its opening stay settles it, so the skeleton goes",
        jump_while_a_column_opens,
    ),
    (
        "Conversation Viewer - history paging > a far scrollbar drag that rests loads the page there under the held pointer, with the view still mounted",
        far_drag,
    ),
    (
        "Conversation Viewer - history paging > a far drag whose read failed asks once more while the pointer rests",
        far_drag_asks_again,
    ),
    (
        "Conversation Viewer - history paging > each far drag gets its own retry for a read that keeps failing, not just the first drag",
        each_drag_asks_again,
    ),
    (
        "Conversation Viewer - history paging > a far drag let go before its page lands holds the placeholders until it does",
        far_drag_let_go,
    ),
    (
        "Conversation Viewer - history paging > the placeholders under a far drag fill a tall window to its bottom",
        placeholders_in_a_tall_window,
    ),
    (
        "Conversation Viewer - history paging > a conversation the tail holds whole never pages",
        whole_conversation,
    ),
]);

/// The first turn that the page has from the beginning.
const LOADED_FROM: u64 = 150;
/// A row that stays moves by a part of a pixel for each new row above it that is measured. Up to 3.75 were seen. Without its hold it would
/// move by a whole page, or by the 48 pixels of the line that says "Loading".
const SAME_PLACE: f64 = 6.0;
const LOADING: &str = "Loading earlier messages";
/// A read that failed is asked again after a second.
const NEXT_TRY: u64 = 8_000;

/// A read that the page asked the core for.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    conversation_id: String,
    direction: String,
    cursor: Option<String>,
    position: Option<f64>,
}

/// What happens to a read.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Answer,
    /// It waits for `release`, and has its answer then.
    Hold,
    /// It waits for `release`, and has this answer then.
    HoldThen(Value),
    Give(Value),
}

fn failed() -> Step {
    Step::Give(json!({ "status": "unavailable", "reason": "read_failed" }))
}

/// The app, and the window of the conversation once it was asked for.
struct Conversation {
    page: Page,
    view: Locator,
    /// The line above the first turn, which says that more is read or that it failed.
    edge: Locator,
    /// Gray boxes in place of the turns that are not there yet.
    skeleton: Locator,
}

impl Conversation {
    #[track_caller]
    fn launch() -> Self {
        Self::launch_in(None)
    }

    #[track_caller]
    fn launch_in(size: Option<(u32, u32)>) -> Self {
        let page = OneAgent {
            size,
            ..seeded(include_str!("seeds/conversation_paging.js"))
        }
        .launch();
        Self {
            view: page.get_by_test_id("conversation-scroll-container"),
            edge: page.get_by_test_id("conversation-edge-top"),
            skeleton: page.get_by_test_id("conversation-skeleton"),
            page,
        }
    }

    /// Asks for a window that may have only the skeleton to show.
    #[track_caller]
    fn request(&self, session: &str, tab: &Value) {
        ask_for(&self.page, session, tab);
        expect(&self.page.get_by_test_id("conversation-titlebar")).to_be_visible();
    }

    #[track_caller]
    fn open(&self, session: &str, tab: &Value) {
        self.request(session, tab);
        let view = self.page.get_by_test_id("conversation-view");
        expect(&view).to_be_visible();
        // The window grows as it comes, and the scrollbar moves with it. A drag that was measured meanwhile would miss it.
        view.evaluate(
            r#"async (view) => {
              const running = view.closest('[data-testid^="window-frame-"]')?.getAnimations() ?? [];
              await Promise.all(running.map((one) => one.finished.catch(() => undefined)));
            }"#,
        );
    }

    /// Opens the long conversation, which shows its last turn.
    #[track_caller]
    fn open_at_the_end(&self) {
        self.open("session-long", &Value::Null);
        self.expect_words("PAGED_TURN_199");
    }

    #[track_caller]
    fn expect_words(&self, words: &str) {
        expect(&self.page.get_by_text(words)).to_be_visible();
    }

    #[track_caller]
    fn plan_reads(&self, direction: Option<&str>, steps: &[Step]) {
        self.page.evaluate_with(
            "([direction, steps]) => { window.__planReads(direction, steps); }",
            json!([direction, steps]),
        );
    }

    /// The search asks for a turn that the page does not have. Turns around this place are in the answer.
    #[track_caller]
    fn ask_for_far_turn(&self, turn: &str, position: u64, is_held: bool) {
        self.page.evaluate_with(
            "([position, isHeld]) => { window.__planLookup(position, isHeld); }",
            json!([position, is_held]),
        );
        scroll_to_turn(&self.page, turn);
    }

    #[track_caller]
    fn lookups(&self) -> usize {
        self.page
            .read("() => window.__mockTranscriptLocateCalls?.length ?? 0", ())
    }

    #[track_caller]
    fn release(&self) {
        self.page.evaluate("() => { window.__release(); }");
    }

    #[track_caller]
    fn reads(&self) -> Vec<Read> {
        self.page
            .read("() => window.__mockTranscriptPageCalls ?? []", ())
    }

    #[track_caller]
    fn reads_in(&self, direction: &str) -> Vec<Read> {
        let mut reads = self.reads();
        reads.retain(|read| read.direction == direction);
        reads
    }

    /// Turns the wheel, which also ends the page's own way to the place where it opens, and scrolls to `top`.
    #[track_caller]
    fn wheel(&self, turn: f64, top: Option<f64>) {
        self.view.evaluate_with(
            "(view, [turn, top]) => {
              view.dispatchEvent(new WheelEvent('wheel', { deltaY: turn }));
              if (top !== null) view.scrollTop = top;
            }",
            json!([turn, top]),
        );
    }

    #[track_caller]
    fn scroll_to_top(&self) {
        self.wheel(-100.0, Some(0.0));
    }

    /// The upper edge of the message in the window, when the turn is drawn.
    #[track_caller]
    fn top_of(&self, turn: u64) -> Option<f64> {
        let top = row(&self.page, &format!("turn-{turn}")).evaluate_all(
            "([row]) => (row ? (row.firstElementChild?.firstElementChild ?? row).getBoundingClientRect().top : null)",
        );
        top.as_f64()
    }

    /// Waits until the turn is where it was.
    #[track_caller]
    fn expect_top_of(&self, turn: u64, before: f64) {
        poll(|| self.top_of(turn))
            .until(|top| top.is_some_and(|top| (top - before).abs() <= SAME_PLACE));
    }

    #[track_caller]
    fn expect_loaded(&self, turn: u64) {
        expect(&row(&self.page, &format!("turn-{turn}"))).to_have_count(1);
    }

    /// The numbers of the turns that are drawn.
    #[track_caller]
    fn drawn(&self) -> Vec<u64> {
        let turns = self
            .page
            .locator(r#"[data-turn-uuid^="turn-"]"#)
            .evaluate_all("(rows) => rows.map((row) => Number(row.dataset.turnUuid.slice(5)))");
        serde_json::from_value(turns).expect("a list of numbers")
    }

    /// Whether turns are drawn that the page did not have in the beginning.
    #[track_caller]
    fn has_older(&self) -> bool {
        self.drawn().iter().any(|turn| *turn < LOADED_FROM)
    }

    /// Marks the element of the view. One that is made anew has no mark.
    #[track_caller]
    fn mark_view(&self) {
        self.view.evaluate("(view) => { view.__isMarked = true; }");
    }

    #[track_caller]
    fn is_marked(&self) -> bool {
        self.view.evaluate("(view) => view.__isMarked === true") == json!(true)
    }

    #[track_caller]
    fn open_menu(&self) {
        self.page
            .get_by_test_id("conversation-titlebar")
            .get_by_role(&Role::named("button", "Actions"))
            .click();
    }

    #[track_caller]
    fn jump_to_start(&self) {
        self.open_menu();
        self.page
            .get_by_test_id("conversation-jump-to-start")
            .click();
    }

    fn rail(&self) -> Locator {
        self.page.get_by_test_id("conversation-scrollbar-rail")
    }

    /// Where the thumb of the scrollbar is, and where its rail.
    #[track_caller]
    fn scrollbar(&self) -> (Area, Area) {
        let thumb = self
            .page
            .get_by_test_id("conversation-scrollbar-thumb")
            .try_bounding_box();
        present(thumb.zip(self.rail().try_bounding_box()), "scrollbar")
    }

    /// Takes the thumb, and carries it there in one move. A slow drag through these short pages would have each of them read on the way.
    #[track_caller]
    fn carry(&self, thumb: Area, to: f64) {
        let (x, y) = thumb.middle();
        self.page.mouse_move(x, y);
        self.page.mouse_down();
        self.page.mouse_move(x, to);
    }

    /// Carries the thumb to turn 50 or so, far from what is loaded.
    #[track_caller]
    fn carry_far(&self) {
        let (thumb, rail) = self.scrollbar();
        self.carry(thumb, quarter(rail));
    }
}

fn quarter(rail: Area) -> f64 {
    rail.y + rail.height * 0.25
}

fn executing() -> Value {
    json!({ "swimlaneId": "lane-executing" })
}

fn reads_above() {
    let conversation = Conversation::launch();
    conversation.plan_reads(None, &[Step::Hold]);
    conversation.open_at_the_end();
    let search = conversation
        .page
        .get_by_placeholder("Search loaded messages");
    expect(&search).to_be_visible();
    assert_eq!(conversation.reads().len(), 0);

    conversation.scroll_to_top();
    expect(&conversation.edge).to_contain_text(LOADING);
    poll(|| conversation.reads().len()).to_be(1);
    let read = &conversation.reads()[0];
    assert_eq!(
        (
            read.conversation_id.as_str(),
            read.direction.as_str(),
            read.cursor.as_deref()
        ),
        ("conversation-long", "before", Some("j:15000"))
    );

    let before = present(conversation.top_of(150), "row of turn 150");
    conversation.release();
    conversation.expect_loaded(149);
    conversation.expect_top_of(150, before);
    // The new top is far away, so nothing asks for more.
    assert_eq!(conversation.reads().len(), 1);
}

fn empty_page() {
    let conversation = Conversation::launch();
    // Without columns no line of one comes above the first turn, so only the line that says "Loading" goes.
    conversation
        .page
        .evaluate("() => { window.__mockTaskRoutes = {}; }");
    conversation.open_at_the_end();
    conversation.plan_reads(
        None,
        &[Step::HoldThen(json!({
            "status": "ok",
            "conversationId": "conversation-long",
            "sourceToken": "jsonl:fixture",
            "startCursor": "j:15000",
            "endCursor": "j:15000",
            "startPosition": 15_000,
            "endPosition": 15_000,
            "totalPosition": 20_000,
            "reachedStart": true,
            "reachedEnd": true,
            "entries": [],
        }))],
    );
    // Near enough to the top for a read, and so far from it that a wrong move is not cut off there.
    conversation.wheel(-100.0, Some(300.0));
    poll(|| conversation.reads_in("before").len()).to_be(1);
    expect(&conversation.edge).to_contain_text(LOADING);

    // The first turn that is wholly in view is the one somebody reads.
    let reader = conversation.view.evaluate(
        r#"(view) => {
          const top = view.getBoundingClientRect().top;
          const rows = [...view.querySelectorAll('[data-turn-uuid^="turn-"]')];
          const first = rows.find((row) => row.getBoundingClientRect().top >= top);
          return first ? Number(first.dataset.turnUuid.slice(5)) : null;
        }"#,
    );
    let reader = present(reader.as_u64(), "turn in view");
    let before = present(conversation.top_of(reader), "row of that turn");

    conversation.release();
    expect(&conversation.edge).to_have_count(0);
    conversation.expect_top_of(reader, before);
}

fn one_read_at_a_time() {
    let conversation = Conversation::launch();
    conversation.plan_reads(None, &[Step::Hold]);
    conversation.open_at_the_end();
    conversation.scroll_to_top();
    poll(|| conversation.reads().len()).to_be(1);
    // Away from the top and back.
    conversation.wheel(100.0, Some(1_000_000.0));
    conversation.scroll_to_top();
    expect(&conversation.edge).to_contain_text(LOADING);
    assert_eq!(conversation.reads().len(), 1);
}

fn result_of_the_search() {
    let conversation = Conversation::launch();
    conversation.ask_for_far_turn("turn-30", 3_000, false);
    conversation.open("session-long", &Value::Null);
    expect_some(&highlight(&conversation.page, "turn-30"));
    assert_eq!(conversation.lookups(), 1);
}

fn opens_a_column() {
    let conversation = Conversation::launch();
    conversation.open("session-long", &executing());
    conversation.expect_words("PAGED_TURN_5 ");
    let divider = conversation
        .page
        .get_by_test_id("conversation-row-route-divider");
    expect(&divider.first()).to_be_visible();
    // Between its two stays the task was in another column, so nothing more is read for this one.
    expect(&conversation.edge).to_have_count(0);
    let reads = conversation.reads();
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0].direction, "around");
    assert!(reads[0].position.is_some_and(|place| place < 1_500.0));
}

fn asks_for_the_times_again() {
    let conversation = Conversation::launch();
    let page = &conversation.page;
    // Where a stay is in the file is known only by the times of the turns.
    page.evaluate(
        "() => {
          const answer = window.__mockTranscriptsTimelineOverride;
          window.__timelineCalls = 0;
          window.__mockTranscriptsTimelineOverride = (input) => {
            window.__timelineCalls += 1;
            return window.__timelineCalls === 1 ? { status: 'unavailable', reason: 'worker_unavailable' } : answer(input);
          };
        }",
    );
    conversation.open("session-long", &executing());
    conversation.expect_words("PAGED_TURN_5 ");
    assert_eq!(page.evaluate("() => window.__timelineCalls"), json!(2));
    let reads = conversation.reads();
    assert_eq!(reads.len(), 1);
    assert!(reads[0].position.is_some_and(|place| place < 1_500.0));
}

fn failed_read() {
    let conversation = Conversation::launch();
    conversation.plan_reads(None, &[failed()]);
    conversation.open_at_the_end();
    conversation.scroll_to_top();
    expect(&conversation.edge).to_contain_text("Couldn't load earlier messages");

    conversation.plan_reads(None, &[Step::Answer]);
    conversation
        .page
        .get_by_test_id("conversation-edge-top-retry")
        .click();
    conversation.expect_loaded(149);
}

fn busy_core() {
    // The page waits a second before each new try.
    set_timeout(45_000);
    let conversation = Conversation::launch();
    let busy = || Step::Give(json!({ "status": "busy" }));
    conversation.plan_reads(Some("before"), &[busy(), busy(), Step::Hold]);
    conversation.open_at_the_end();
    conversation.scroll_to_top();

    poll(|| conversation.page.evaluate("() => typeof window.__release"))
        .timeout(10_000)
        .to_be("function");
    assert!(conversation.reads_in("before").len() >= 3);
    // For the reader it is one read that takes its time.
    let retry = conversation
        .page
        .get_by_test_id("conversation-edge-top-retry");
    expect(&conversation.edge).to_contain_text(LOADING);
    expect(&retry).to_have_count(0);

    conversation.release();
    conversation.expect_loaded(149);
    expect(&retry).to_have_count(0);
}

fn rewritten_file() {
    let conversation = Conversation::launch();
    let page = &conversation.page;
    let reset = json!({ "status": "reset", "conversationId": "conversation-long" });
    conversation.plan_reads(
        Some("before"),
        &[Step::Answer, Step::Give(reset), Step::Answer],
    );
    conversation.open_at_the_end();
    conversation.scroll_to_top();
    conversation.expect_loaded(149);
    conversation.mark_view();

    // The second read is the one that finds another file.
    conversation.scroll_to_top();
    poll(|| conversation.reads_in("before").len()).to_be(2);
    assert_eq!(
        conversation.reads_in("before")[1].cursor.as_deref(),
        Some("j:11000")
    );
    // The view begins anew, at the end. That turn 149 is not drawn would prove nothing, because no row far from the reader is.
    poll(|| conversation.is_marked()).to_be(false);
    expect(&page.get_by_text("PAGED_TURN_199")).to_be_in_viewport();
    // It is no failure.
    expect(&page.get_by_test_id("conversation-edge-top-retry")).to_have_count(0);
    expect(&conversation.edge).to_contain_text(LOADING);

    // The page that was loaded is gone too, so the next read begins where the first one did.
    conversation.scroll_to_top();
    poll(|| conversation.reads_in("before").len()).to_be(3);
    assert_eq!(
        conversation.reads_in("before")[2].cursor.as_deref(),
        Some("j:15000")
    );
}

fn jumps() {
    let conversation = Conversation::launch();
    let page = &conversation.page;
    conversation.open_at_the_end();
    conversation.jump_to_start();
    conversation.expect_words("PAGED_TURN_0 ");
    let reads = conversation.reads();
    assert!(
        reads
            .iter()
            .any(|read| read.direction == "around" && read.position == Some(0.0)),
        "{reads:?}"
    );
    expect(&conversation.edge).to_have_count(0);
    let lower_edge = page.get_by_test_id("conversation-edge-bottom");
    expect(&lower_edge).to_have_count(1);

    page.get_by_test_id("conversation-jump-to-latest").click();
    conversation.expect_words("PAGED_TURN_199");
    expect(&lower_edge).to_have_count(0);
}

fn jump_during_a_lookup() {
    let conversation = Conversation::launch();
    // Turn 100 is neither in the page of the start nor in what is loaded.
    conversation.ask_for_far_turn("turn-100", 10_000, true);
    conversation.request("session-long", &Value::Null);
    expect(&conversation.skeleton).to_be_visible();
    poll(|| conversation.lookups()).to_be(1);
    // The skeleton is there in place of the whole view, and with it of this button.
    let latest = conversation
        .page
        .get_by_test_id("conversation-jump-to-latest");
    expect(&latest).to_have_count(0);

    // The answer is still out, and nobody waits for it any more.
    conversation.jump_to_start();
    conversation.expect_words("PAGED_TURN_0 ");
    expect(&conversation.skeleton).to_have_count(0);

    // When it comes after all, the view stays the one it is.
    conversation.mark_view();
    conversation.release();
    conversation.expect_words("PAGED_TURN_0 ");
    assert!(conversation.is_marked());
    assert_eq!(conversation.lookups(), 1);
}

fn jump_to_what_is_loaded() {
    let conversation = Conversation::launch();
    conversation.open_at_the_end();
    conversation.jump_to_start();
    conversation.expect_words("PAGED_TURN_0 ");

    conversation.ask_for_far_turn("turn-100", 10_000, true);
    expect(&conversation.skeleton).to_be_visible();
    poll(|| conversation.lookups()).to_be(1);

    let before = conversation.reads_in("around").len();
    conversation.jump_to_start();
    conversation.expect_words("PAGED_TURN_0 ");
    expect(&conversation.skeleton).to_have_count(0);
    assert_eq!(conversation.reads_in("around").len(), before);
    // So that nothing is left waiting when the page closes.
    conversation.release();
}

fn jump_while_a_column_opens() {
    let conversation = Conversation::launch();
    conversation.plan_reads(None, &[Step::Hold, Step::Answer]);
    conversation.request("session-long", &executing());
    poll(|| conversation.reads().len()).to_be(1);
    expect(&conversation.skeleton).to_be_visible();

    // The read is still out, and nobody waits for it any more.
    conversation.jump_to_start();
    conversation.expect_words("PAGED_TURN_5 ");
    expect(&conversation.skeleton).to_have_count(0);

    conversation.mark_view();
    conversation.release();
    conversation.expect_words("PAGED_TURN_5 ");
    expect(&conversation.skeleton).to_have_count(0);
    assert!(conversation.is_marked());
}

fn far_drag() {
    let conversation = Conversation::launch();
    let page = &conversation.page;
    conversation.open_at_the_end();
    conversation.wheel(0.0, None);
    // The rail stands for the whole conversation, of which the last quarter is loaded.
    expect(&conversation.rail()).to_be_visible();
    let (thumb, rail) = conversation.scrollbar();
    assert!(thumb.y - rail.y > rail.height * 0.5);
    conversation.mark_view();

    conversation.carry(thumb, quarter(rail));
    expect(&conversation.skeleton).to_be_visible();
    expect(&page.get_by_test_id("conversation-scrollbar-bubble")).to_be_visible();

    // The mouse rests, with its button still down, and the turns of that place come.
    poll(|| conversation.reads_in("around").len()).to_be(1);
    let place = conversation.reads_in("around")[0].position;
    assert!(place.is_some_and(|place| place > 2_000.0), "{place:?}");
    assert!(place.is_some_and(|place| place < 10_000.0), "{place:?}");
    expect(&conversation.skeleton).to_have_count(0);
    let drawn = conversation.drawn();
    assert!(!drawn.is_empty());
    assert!(
        drawn.iter().any(|turn| *turn < LOADED_FROM),
        "{drawn:?} was there before"
    );
    assert!(conversation.is_marked());

    page.mouse_up();
    assert_eq!(conversation.reads_in("around").len(), 1);
}

fn far_drag_asks_again() {
    let conversation = Conversation::launch();
    conversation.open_at_the_end();
    conversation.wheel(0.0, None);
    conversation.plan_reads(Some("around"), &[failed(), Step::Answer]);
    conversation.carry_far();

    // The mouse does not move any more. The drag asks again by itself.
    poll(|| conversation.reads_in("around").len()).to_be(2);
    expect(&conversation.skeleton).to_have_count(0);
    assert!(conversation.has_older());
    conversation.page.mouse_up();
    assert_eq!(conversation.reads_in("around").len(), 2);
}

fn each_drag_asks_again() {
    set_timeout(45_000);
    let conversation = Conversation::launch();
    conversation.open_at_the_end();
    conversation.wheel(0.0, None);
    conversation.plan_reads(Some("around"), &[failed()]);
    // Past the upper end of the rail, which is the same place each time.
    let carry_to_the_top = || {
        let (thumb, rail) = conversation.scrollbar();
        conversation.carry(thumb, rail.y - 10.0);
    };
    let expect_reads = |count: usize| {
        poll(|| conversation.reads_in("around").len())
            .timeout(NEXT_TRY)
            .to_be(count);
    };

    // It asks as the mouse rests, once more after the failure, and again as the button goes up.
    carry_to_the_top();
    expect_reads(2);
    conversation.page.mouse_up();
    expect_reads(3);
    // Then the old rows are back, and the thumb is where they are.
    expect(&conversation.skeleton).to_have_count(0);

    let before = conversation.reads_in("around").len();
    carry_to_the_top();
    expect_reads(before + 2);
    let mut places: Vec<Option<f64>> = conversation
        .reads_in("around")
        .iter()
        .map(|read| read.position)
        .collect();
    places.dedup();
    assert_eq!(places.len(), 1, "{places:?}");
    conversation.page.mouse_up();
}

fn far_drag_let_go() {
    let conversation = Conversation::launch();
    conversation.open_at_the_end();
    conversation.wheel(0.0, None);
    conversation.plan_reads(None, &[Step::Hold]);
    conversation.carry_far();
    conversation.page.mouse_up();

    // The old rows do not come back in between.
    poll(|| conversation.reads_in("around").len()).to_be(1);
    expect(&conversation.skeleton).to_be_visible();
    conversation.release();
    expect(&conversation.skeleton).to_have_count(0);
    assert!(conversation.has_older());
    assert_eq!(conversation.reads_in("around").len(), 1);
}

/// Where to press the thumb, how far down to carry it, and what lies on top at that point.
#[derive(Deserialize)]
struct Grip {
    x: f64,
    y: f64,
    to: f64,
    on_top: Option<String>,
}

/// Reads it once the scrollbar has stood still for three frames. The thumb follows the rows, and those are still measured.
#[track_caller]
fn grip(page: &Page) -> Grip {
    page.read(
        r#"async () => {
          const box = (part) => document.querySelector(`[data-testid="conversation-scrollbar-${part}"]`).getBoundingClientRect();
          const end = performance.now() + 3000;
          let before = '';
          for (let still = 0; still < 3 && performance.now() < end;) {
            await new Promise((resolve) => requestAnimationFrame(resolve));
            const now = JSON.stringify([box('rail'), box('thumb')]);
            still = now === before ? still + 1 : 0;
            before = now;
          }
          const [rail, thumb] = [box('rail'), box('thumb')];
          const [x, y] = [thumb.x + thumb.width / 2, thumb.y + thumb.height / 2];
          const onTop = document.elementFromPoint(x, y)?.closest('[data-testid]');
          return { x, y, to: rail.y + rail.height * 0.25, on_top: onTop?.dataset.testid ?? null };
        }"#,
        (),
    )
}

fn placeholders_in_a_tall_window() {
    let conversation = Conversation::launch_in(Some((1920, 2160)));
    let page = &conversation.page;
    conversation.open_at_the_end();
    conversation.wheel(0.0, None);
    conversation.plan_reads(None, &[Step::Hold]);
    // A press that missed the thumb becomes no drag by any later move, so each try begins anew. One that missed reads nothing.
    until_it_passes(15_000, || {
        let grip = grip(page);
        let on_top = grip.on_top.as_deref();
        assert!(
            matches!(
                on_top,
                Some("conversation-scrollbar-rail" | "conversation-scrollbar-thumb")
            ),
            "{on_top:?} lies over the thumb"
        );
        page.mouse_move(grip.x, grip.y);
        page.mouse_down();
        page.mouse_move_in(grip.x, grip.to, 8);
        if !conversation.skeleton.comes_to_be("visible", 1_500) {
            page.mouse_up();
            panic!("the drag shows no placeholders");
        }
    });
    let (height, below): (f64, f64) = {
        let sizes = conversation.skeleton.evaluate(
            "(skeleton) => {
              const box = skeleton.getBoundingClientRect();
              return [box.height, box.bottom - skeleton.lastElementChild.getBoundingClientRect().bottom];
            }",
        );
        serde_json::from_value(sizes).expect("two numbers")
    };
    // A lower one would be full with a few boxes.
    assert!(height > 900.0);
    assert!(below <= 0.0);
    page.mouse_up();
}

fn whole_conversation() {
    let conversation = Conversation::launch();
    let page = &conversation.page;
    conversation.open("session-short", &Value::Null);
    conversation.expect_words("PAGED_TURN_2");
    expect(&conversation.edge).to_have_count(0);
    expect(&page.get_by_placeholder("Search this conversation")).to_be_visible();
    conversation.scroll_to_top();
    assert_eq!(conversation.reads().len(), 0);
    conversation.open_menu();
    expect(&page.get_by_test_id("conversation-jump-to-start")).to_have_count(0);
}

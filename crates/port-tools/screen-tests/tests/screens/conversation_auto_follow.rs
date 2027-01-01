//! A conversation that goes on: who is at its end sees each new turn, and who has scrolled up to read is left alone.
//!
//! Only a window without the focus and without the mouse over it follows, so nothing here moves the mouse. Whether the view is at its end
//! shows in the button "Jump to latest", which is there exactly when it is not.
use serde_json::Value;

use super::conversation_viewer::conversations::{ask_for, seeded};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Conversation auto-follow gate > a live append follows the tail when at the bottom, but leaves scroll position alone when scrolled away from it",
        follows_at_the_end_only,
    ),
    (
        "Conversation auto-follow gate > opening a card at the tail leaves the scroll position alone",
        card_at_the_end,
    ),
]);

const SEED: &str = include_str!("seeds/conversation_auto_follow.js");
/// Two more turns, a tool and what it answered.
const CARD: &str = "{
  const { assistant, tool, result } = window.__turns;
  const lines = Array.from({ length: 12 }, (_, line) => `CARD_LINE_${line}`).join('\\n');
  window.__rows.push(
    assistant('turn-card', Date.now() + 70, tool('tool-card', 'Read', { file: 'notes.txt' })),
    result('turn-card-result', Date.now() + 71, 'tool-card', lines),
  );
}";
/// The page asks for news every two and a half seconds.
const NEWS: u64 = 10_000;
/// The height of all turns and how much of it is below the view, once neither the place of the view nor the height changed for 20
/// frames, which is longer than the 150 ms after which the list takes a scroll to be over. `null` when one of them still changes
/// after two seconds of frames.
const REST: &str = "async (element) => {
  let last = '';
  let still = 0;
  for (let frame = 0; frame < 120; frame += 1) {
    await new Promise((resolve) => requestAnimationFrame(resolve));
    const now = `${element.scrollTop}/${element.scrollHeight}`;
    still = now === last ? still + 1 : 0;
    last = now;
    if (still === 20) return [element.scrollHeight, element.scrollHeight - element.clientHeight - element.scrollTop];
  }
  return null;
}";

struct Conversation {
    page: Page,
    view: Locator,
    jump_to_latest: Locator,
}

impl Conversation {
    #[track_caller]
    fn open(more: &str) -> Self {
        let page = seeded(&format!("{SEED}\n{more}")).launch();
        ask_for(&page, "session-live", &Value::Null);
        expect(&page.get_by_test_id("conversation-window")).to_be_visible();
        // A window gets the focus as it opens, so it can lose it only now.
        page.evaluate(
            "() => { window.__zustandStores.window.setState({ focusedWindowId: null }); }",
        );
        Self {
            view: page.get_by_test_id("conversation-scroll-container"),
            jump_to_latest: page.get_by_test_id("conversation-jump-to-latest"),
            page,
        }
    }

    #[track_caller]
    fn append(&self, texts: &[&str]) {
        self.page
            .evaluate_with("(texts) => { window.__append(texts); }", texts);
    }

    #[track_caller]
    fn pixels(&self, property: &str) -> f64 {
        let pixels = self
            .view
            .evaluate_with("(element, property) => element[property]", property);
        pixels.as_f64().expect("a number of pixels")
    }

    /// Waits until the view stands still with `is_there` true for what is below it, and gives back the height of all turns.
    ///
    /// The view scrolls by itself for some frames after it opens and while it follows a new turn, and as long as it does it takes
    /// a scroll from here back to the end.
    #[track_caller]
    fn height_at_rest(&self, is_there: impl Fn(f64) -> bool) -> f64 {
        let rest = poll(|| {
            let rest = self.view.evaluate(REST);
            serde_json::from_value::<Option<(f64, f64)>>(rest).expect("a height and what is below")
        })
        .timeout(NEWS)
        .until(|rest| rest.is_some_and(|(_, below)| is_there(below)));
        rest.expect("a view at rest").0
    }

    /// The lowest place that the view reaches in the next 30 frames. A smooth scroll has not moved yet when it begins.
    #[track_caller]
    fn furthest(&self) -> f64 {
        let furthest = self.view.evaluate(
            "async (element) => {
              let furthest = element.scrollTop;
              for (let frame = 0; frame < 30; frame += 1) {
                await new Promise((resolve) => requestAnimationFrame(resolve));
                furthest = Math.max(furthest, element.scrollTop);
              }
              return furthest;
            }",
        );
        furthest.as_f64().expect("a number of pixels")
    }
}

/// Less than this below the view is its end: a page rounds where it scrolls to.
const fn is_the_end(below: f64) -> bool {
    below < 2.0
}

/// Both in one case, because a view that never follows would pass the second half alone, and one that always does the first.
fn follows_at_the_end_only() {
    set_timeout(45_000);
    let conversation = Conversation::open("");
    let Conversation {
        page,
        view,
        jump_to_latest,
    } = &conversation;
    expect(&page.get_by_test_id("conversation-view")).to_be_visible();
    // It opens at the end, and there is something to scroll.
    let before = conversation.height_at_rest(is_the_end);
    assert!(before > conversation.pixels("clientHeight"));
    expect(jump_to_latest).to_have_count(0);

    conversation.append(&["LIVE_APPEND_MARKER_ONE"]);
    expect(&view.locator(r#"[data-turn-uuid="turn-added-0"]"#))
        .timeout(NEWS)
        .to_be_visible();
    // The new turn is below the view until the view has gone to it.
    conversation.height_at_rest(is_the_end);
    expect(jump_to_latest).to_have_count(0);

    view.evaluate(
        "(element) => { element.scrollTop = 0; element.dispatchEvent(new Event('scroll')); }",
    );
    expect(jump_to_latest).to_be_visible();
    // The height of the first rows was a guess until they were drawn. The right one can be less by more than a new turn adds.
    expect(&view.locator(r#"[data-index="0"]"#)).to_be_visible();
    let height = conversation.height_at_rest(|_| true);

    conversation.append(&["LIVE_APPEND_MARKER_ONE", "LIVE_APPEND_MARKER_TWO"]);
    poll(|| conversation.pixels("scrollHeight"))
        .timeout(NEWS)
        .until(|now| *now > height);
    assert_eq!(conversation.furthest(), 0.0);
    expect(jump_to_latest).to_be_visible();
}

fn card_at_the_end() {
    let conversation = Conversation::open(CARD);
    let page = &conversation.page;
    let toggle = page.get_by_test_id("conversation-tool-toggle");
    expect(&toggle).to_be_visible();
    expect(&conversation.jump_to_latest).to_have_count(0);
    let before = conversation.furthest();
    assert!(before > 0.0);

    // By an event, because a mouse over the window would keep the view from following at all.
    toggle.dispatch_event("click", &Value::Null);
    expect(&toggle).to_have_attribute("aria-expanded", "true");
    expect(&page.get_by_text("CARD_LINE_0")).to_be_visible();
    assert_eq!(conversation.furthest(), before);
    // The card is longer than what is left of the window, so a view that went to the end would have moved.
    let below = conversation.pixels("scrollHeight") - conversation.pixels("clientHeight");
    assert!(below - conversation.pixels("scrollTop") > 50.0);
}

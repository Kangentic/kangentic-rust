//! After a drop on Done one card moves, and it moves into Done.
//!
//! The dragged card once went back to where it came from while the other one flew to Done. A flight moves and fades only by what the
//! browser can do without laying the page out again.
use kangentic_browser_page::Media;
use serde_json::Value;

use crate::app::{WINDOW, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::one_agent::{OneAgent, TASK};
use crate::page::{Open, Page};
use crate::runner::File;

use super::move_to_done_confirm::dragging::{
    SECOND, SECOND_TITLE, TITLE, card_in, completions, drop_on_done, expect_archived, flying,
    one_card, second_card, watch_completions,
};

pub const FILE: File = File::free(&[
    (
        "Move to Done - single coordinated drop (no snap-back) > flying card is the only element in motion; no overlay clone competes",
        one_in_motion,
    ),
    (
        "Move to Done - single coordinated drop (no snap-back) > prefers-reduced-motion collapses the fly to an in-place fade (no transform)",
        reduced_motion,
    ),
    (
        "Move to Done - single coordinated drop (no snap-back) > a second consecutive completion still flies visibly (flying state does not leak)",
        second_flight,
    ),
]);

/// Two cards in Executing.
fn board() -> OneAgent {
    OneAgent {
        after: second_card("lane-2", 1),
        ..one_card(Value::Null)
    }
}

#[track_caller]
fn expect_first_card(page: &Page) {
    expect(&card_in(page, "Executing", TITLE)).to_be_visible();
}

/// Waits for the flying card and gives back how it is drawn in that moment. Looks often, because it is gone after half a second.
/// With `is_on_its_way` it waits until the card has its end as its goal, which is two frames after it came.
#[track_caller]
fn flight(page: &Page, is_on_its_way: bool) -> Value {
    let look = || {
        page.evaluate_with(
            "(isOnItsWay) => {
              const card = document.querySelector('.flying-card');
              if (!card || (isOnItsWay && !card.style.transform.includes('scale(0.6)'))) return null;
              return {
                flying: document.querySelectorAll('.flying-card').length,
                dragged: document.querySelectorAll('.drag-overlay').length,
                transform: card.style.transform,
                transition: card.style.transition,
              };
            }",
            is_on_its_way,
        )
    };
    poll(look)
        .timeout(3_000)
        .pauses(&[30])
        .until(Value::is_object)
}

fn text_of<'a>(flight: &'a Value, name: &str) -> &'a str {
    flight[name].as_str().expect("a style is a text")
}

fn one_in_motion() {
    let page = board().launch();
    expect_first_card(&page);
    watch_completions(&page);
    drop_on_done(&page, TITLE);

    let flight = flight(&page, true);
    assert_eq!(flight["flying"], 1);
    assert_eq!(flight["dragged"], 0);
    let transform = text_of(&flight, "transform");
    assert!(transform.contains("translate3d"));
    assert!(transform.contains("scale(0.6)"));
    let transition = text_of(&flight, "transition");
    assert!(transition.contains("transform"));
    assert!(transition.contains("opacity"));
    assert!(!transition.contains("all"));

    expect_archived(&page, TASK, 3_000);
    expect(&flying(&page)).to_have_count(0);
    // The task went the way of the flight, which also lets its card in Done grow in. A plain move would land just as well.
    poll(|| completions(&page).1)
        .timeout(3_000)
        .until(|landed| landed.iter().any(|task| task == TASK));
    assert!(completions(&page).0 >= 1);
}

fn reduced_motion() {
    let board = board();
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[&board.seed(), &board.after]);
    page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    load_app(&page);
    page.wait_for_selector("text=Kangentic", 15_000);
    expect_first_card(&page);
    drop_on_done(&page, TITLE);

    let flight = flight(&page, false);
    let transition = text_of(&flight, "transition");
    assert!(transition.contains("opacity"));
    assert!(!transition.contains("transform"));
    assert_eq!(text_of(&flight, "transform"), "");

    expect_archived(&page, TASK, 3_000);
    expect(&flying(&page)).to_have_count(0);
}

/// The second card once began where the first had ended, faded out, and nobody saw it fly.
fn second_flight() {
    let page = board().launch();
    drop_on_done(&page, TITLE);
    expect_archived(&page, TASK, 3_000);
    expect(&flying(&page)).to_have_count(0);

    page.evaluate(
        "() => {
          window.__brightest = 0;
          const look = () => {
            const card = document.querySelector('.flying-card');
            const opacity = card ? parseFloat(getComputedStyle(card).opacity) : 0;
            if (opacity > window.__brightest) window.__brightest = opacity;
            window.__nextLook = requestAnimationFrame(look);
          };
          look();
        }",
    );
    drop_on_done(&page, SECOND_TITLE);
    expect_archived(&page, SECOND, 3_000);
    let brightest: f64 = page.read(
        "() => { cancelAnimationFrame(window.__nextLook); return window.__brightest; }",
        (),
    );
    assert!(brightest > 0.5, "the card was never more than {brightest}");
}

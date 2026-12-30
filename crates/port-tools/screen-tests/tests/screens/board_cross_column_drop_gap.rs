//! A card that is dragged over another column opens a gap there, and lands where the gap was. Without these tests it can land in another
//! place than the one shown, cards can jump back and forth under the pointer, and a gap can stay open after the drag.
use std::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{WINDOW, fill, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Area, Find};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "the gap opens under the ghost, follows it, goes to the end past the last card, and the card lands there",
        gap_follows_to_the_end,
    ),
    (
        "the gap follows the ghost where `over` stays on the same card",
        gap_follows_over_one_card,
    ),
    (
        "a drop lands at the slot the gap showed",
        drop_lands_in_the_gap,
    ),
    (
        "frame-sampled: a ghost held at the column boundary moves no card from frame to frame",
        still_at_the_boundary,
    ),
    (
        "frame-sampled: the drop hands the gap to the landed card with no card jumping",
        no_jump_after_the_drop,
    ),
    (
        "nothing parts over Done or after Escape, and an empty column shows the slot card at its top",
        done_escape_and_empty,
    ),
    (
        "a card dragged out of Done is restored at the slot the gap showed",
        restored_in_the_gap,
    ),
    (
        "a card the board filter hides closes the gap as soon as it lands, not at the fallback",
        hidden_by_the_filter,
    ),
    (
        "a ghost carried on from one column to the next closes the first column's gap as the second opens",
        on_to_the_next_column,
    ),
    (
        "the settle a drop holds on the parted cards is released, leaving no settle and no gap value behind",
        hold_is_released,
    ),
    (
        "a drag started right after a drop takes the drop's hold away, and its own column parts normally",
        drag_inside_the_hold,
    ),
    (
        "a move main rejects leaves no gap behind, and the card goes back",
        rejected_move,
    ),
    (
        "a move the workflow lock would refuse parts nothing, though the card is not locked",
        refused_by_the_workflow,
    ),
    (
        "a drop before the third card of a lane whose positions have gaps lands where the gap showed",
        positions_with_gaps_before_the_third,
    ),
    (
        "a drop past the last card of a lane whose positions have gaps lands where the gap showed",
        positions_with_gaps_past_the_last,
    ),
    (
        "a card dragged out of Done to the end of a lane whose positions have gaps lands last",
        restored_to_the_end,
    ),
]);

const MOVER: &str = "task-mover";
const PLANNING_CARDS: [&str; 3] = ["task-planning-0", "task-planning-1", "task-planning-2"];
const ARCHIVED: &str = "task-archived";
const TODO_OTHER: &str = "task-todo-other";
/// Planning after the mover has landed in front of its second card.
const LANDED_SECOND: [&str; 4] = [
    PLANNING_CARDS[0],
    MOVER,
    PLANNING_CARDS[1],
    PLANNING_CARDS[2],
];

const TODO: &str = r#"[data-swimlane-name="To Do"]"#;
const PLANNING: &str = r#"[data-swimlane-name="Planning"]"#;
const EXECUTING: &str = r#"[data-swimlane-name="Executing"]"#;
const ARCHIVED_CARD: &str = r#"[data-swimlane-name="Done"] [data-task-id="task-archived"]"#;
/// The dragged card under the pointer.
const GHOST: &str = ".drag-overlay";
/// The dimmed copy of the dragged card in the gap.
const SLOT: &str = "[data-drop-slot][data-visible]";
const ANY_GAP: &str = "[data-drop-shift], [data-drop-slot][data-visible]";
/// The space between two cards.
const SPACE: f64 = 8.0;

const NOTHING: [&str; 0] = [];
const USUAL_POSITIONS: [i64; 3] = [0, 1, 2];
/// An archived card leaves its position behind, so a lane of a user looks like this. A move writes such a position, and not the
/// place among the cards that the gap shows.
const POSITIONS_WITH_GAPS: [i64; 3] = [0, 5, 9];

/// A function for the page that has the state of the board as `board`, and its argument as `given`.
macro_rules! with_board {
    ($body:literal) => {
        concat!(
            "async (given) => { const board = window.__zustandStores.board.getState(); ",
            $body,
            " }"
        )
    };
}

/// The page before it loads the app.
#[track_caller]
fn seeded(planning_positions: [i64; 3], is_in_workflow: bool) -> Page {
    let seed = fill(
        include_str!("seeds/board_cross_column_drop_gap.js"),
        &[
            ("PLANNING_POSITIONS", &json!(planning_positions).to_string()),
            ("IS_IN_WORKFLOW", &is_in_workflow.to_string()),
        ],
    );
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    mock_page(&how, &[], &[&seed])
}

#[track_caller]
fn show_board(page: &Page) {
    load_app(page);
    page.locator(&card(MOVER)).wait_visible(15_000);
    page.locator(&card(PLANNING_CARDS[2])).wait_visible(15_000);
}

#[track_caller]
fn launch_at(planning_positions: [i64; 3]) -> Page {
    let page = seeded(planning_positions, false);
    show_board(&page);
    page
}

#[track_caller]
fn launch() -> Page {
    launch_at(USUAL_POSITIONS)
}

/// The board with a clock that can stand still. Until then it goes on as time does.
#[track_caller]
fn launch_with_clock() -> Page {
    let page = seeded(USUAL_POSITIONS, false);
    page.install_clock(None);
    show_board(&page);
    page
}

fn card(id: &str) -> String {
    format!(r#"[data-swimlane-task-list] [data-task-id="{id}"]"#)
}

#[track_caller]
fn area(page: &Page, selector: &str) -> Area {
    page.locator(selector).first().bounding_box()
}

/// Where Planning's cards are. Before a drag that is where they lie without a gap.
#[track_caller]
fn planning_areas(page: &Page) -> [Area; 3] {
    PLANNING_CARDS.map(|id| area(page, &card(id)))
}

/// A drag that goes on: where the pointer is, and how far the middle of the ghost is from it.
struct Drag<'a> {
    page: &'a Page,
    pointer: (f64, f64),
    offset: (f64, f64),
}

impl<'a> Drag<'a> {
    /// Presses on the middle of a card, and goes further than the 5 pixels after which it is a drag.
    #[track_caller]
    fn pick_up(page: &'a Page, selector: &str) -> Self {
        let (x, y) = area(page, selector).middle();
        page.mouse_move(x, y);
        page.mouse_down();
        page.mouse_move_in(x + 10.0, y, 3);
        expect(&page.locator(GHOST)).timeout(3_000).to_have_count(1);
        let ghost = area(page, GHOST).middle();
        Self {
            page,
            pointer: (x + 10.0, y),
            offset: (ghost.0 - (x + 10.0), ghost.1 - y),
        }
    }

    #[track_caller]
    fn ghost_height(&self) -> f64 {
        area(self.page, GHOST).height
    }

    /// Moves the pointer so that the middle of the ghost comes to this point.
    #[track_caller]
    fn move_ghost_to(&mut self, (x, y): (f64, f64)) {
        self.pointer = (x - self.offset.0, y - self.offset.1);
        self.page.mouse_move_in(self.pointer.0, self.pointer.1, 12);
    }

    /// Moves the ghost near the top of Executing, which has no cards. Gives back where its list is.
    #[track_caller]
    fn move_ghost_to_executing(&mut self) -> Area {
        let list = area(self.page, &format!("{EXECUTING} [data-swimlane-task-list]"));
        self.move_ghost_to((list.middle().0, list.y + 80.0));
        list
    }
}

/// Which of these cards have the attribute. One that is not on the board has not.
#[track_caller]
fn cards_with(page: &Page, attribute: &str, ids: &[&str]) -> Vec<bool> {
    page.read(
        r#"({ attribute, ids }) => ids.map((id) => {
          const card = document.querySelector(`[data-swimlane-task-list] [data-task-id="${id}"]`);
          return card?.hasAttribute(attribute) ?? false;
        })"#,
        json!({ "attribute": attribute, "ids": ids }),
    )
}

/// Which of Planning's cards have made room.
#[track_caller]
fn shifted(page: &Page) -> Vec<bool> {
    cards_with(page, "data-drop-shift", &PLANNING_CARDS)
}

#[track_caller]
fn expect_shifted(page: &Page, wanted: [bool; 3]) {
    poll(|| shifted(page)).timeout(3_000).to_be(wanted);
}

/// All that is left of a gap in a lane, or on the whole board: cards that made room, cards that are held, a slot that is seen, and the
/// size of the gap in the style of a card.
#[track_caller]
fn gap_residue(page: &Page, lane: Option<&str>) -> Vec<String> {
    page.read(
        r#"(name) => {
          const scope = name ? document.querySelector(`[data-swimlane-name="${name}"]`) : document;
          if (!scope) throw new Error(`no lane named ${name}`);
          const found = [];
          const add = (element, what) => {
            const lane = element.closest('[data-swimlane-name]')?.getAttribute('data-swimlane-name') ?? 'no lane';
            found.push(`${lane}/${element.getAttribute('data-task-id') ?? 'slot card'}: ${what}`);
          };
          const addAll = (selector, what) => scope.querySelectorAll(selector).forEach((element) => add(element, what));
          addAll('[data-drop-shift]', 'data-drop-shift');
          addAll('[data-drop-settle]', 'data-drop-settle');
          addAll('[data-drop-slot][data-visible]', 'visible slot');
          scope.querySelectorAll('[data-task-id]').forEach((element) => {
            if (element.style.getPropertyValue('--drop-gap') !== '') add(element, 'inline --drop-gap');
          });
          return found;
        }"#,
        lane,
    )
}

#[track_caller]
fn expect_no_residue(page: &Page) {
    poll(|| gap_residue(page, None))
        .timeout(3_000)
        .to_be(NOTHING);
}

/// The tasks of a lane as the page has them, by their positions.
#[track_caller]
fn lane_order(page: &Page, lane: &str) -> Vec<String> {
    page.read(
        with_board!(
            "const lane = board.swimlanes.find((one) => one.name === given);
             return board.tasks.filter((task) => task.swimlane_id === lane?.id)
               .sort((one, other) => one.position - other.position).map((task) => task.id);"
        ),
        lane,
    )
}

#[track_caller]
fn expect_order(page: &Page, lane: &str, wanted: &[&str]) {
    poll(|| lane_order(page, lane)).timeout(3_000).to_be(wanted);
}

/// Planning's tasks and their positions as the core has them, by their positions. The mock moves a task by the rule of the core.
#[track_caller]
fn core_tasks(page: &Page) -> Vec<(String, i64)> {
    page.read(
        with_board!(
            "const lane = board.swimlanes.find((one) => one.name === 'Planning');
             const tasks = await window.electronAPI.tasks.list();
             return tasks.filter((task) => task.swimlane_id === lane?.id)
               .sort((one, other) => one.position - other.position).map((task) => [task.id, task.position]);"
        ),
        (),
    )
}

#[track_caller]
fn core_order(page: &Page) -> Vec<String> {
    core_tasks(page).into_iter().map(|(id, _)| id).collect()
}

/// Planning's cards as they are drawn, from top to bottom. The slot has no id of a task.
#[track_caller]
fn drawn_order(page: &Page) -> Value {
    page.locator(&format!(
        "{PLANNING} [data-swimlane-task-list] [data-task-id]"
    ))
    .evaluate_all("(cards) => cards.map((card) => card.getAttribute('data-task-id') ?? '')")
}

/// Picks up the mover and holds it where Planning's second card is, until that card and the third have made room.
#[track_caller]
fn hold_over_second_card(page: &Page) -> (Drag<'_>, [Area; 3]) {
    let original = planning_areas(page);
    let mut drag = Drag::pick_up(page, &card(MOVER));
    drag.move_ghost_to(original[1].middle());
    expect_shifted(page, [false, true, true]);
    (drag, original)
}

fn gap_follows_to_the_end() {
    let page = launch();
    let (mut drag, original) = hold_over_second_card(&page);
    let ghost_height = drag.ghost_height();
    // The cards and the slot slide to their places, so both are asked for until they are there.
    let has_made_room = || {
        let moved = area(&page, &card(PLANNING_CARDS[1])).y - original[1].y;
        (moved - (ghost_height + SPACE)).abs() <= 2.0
    };
    poll(has_made_room).timeout(3_000).to_be(true);
    let slot = format!("{PLANNING} {SLOT}");
    let is_slot_in_the_gap = || {
        let slot = area(&page, &slot);
        (slot.y - original[1].y).abs() <= 2.0 && (slot.height - ghost_height).abs() <= 2.0
    };
    poll(is_slot_in_the_gap).timeout(3_000).to_be(true);

    // The slot is a picture of the card. Nothing in it may answer to the keyboard, to a screen reader or to who looks for the task.
    let copy = page.evaluate_with(
        "(selector) => {
          const slot = document.querySelector(selector);
          const names = [
            'data-task-id', 'data-testid', 'id', 'tabindex', 'role',
            'aria-roledescription', 'aria-describedby', 'aria-description', 'aria-pressed', 'aria-disabled',
          ];
          const liveAttributes = [...slot.querySelectorAll('*')].flatMap((element) => names
            .filter((name) => element.hasAttribute(name))
            .map((name) => `${element.tagName.toLowerCase()}[${name}]`));
          const root = slot.firstElementChild;
          return {
            text: slot.textContent ?? '',
            opacity: getComputedStyle(slot).opacity,
            liveAttributes,
            hasCopyRoot: root !== null,
            liftedElements: slot.querySelectorAll('.shadow-xl').length,
            rootInlineMotion: root && {
              transform: root.style.transform, transition: root.style.transition, opacity: root.style.opacity,
            },
          };
        }",
        &slot,
    );
    let text = copy["text"].as_str().unwrap_or_default();
    assert!(text.contains("Mover"), "the slot says {text}");
    assert_eq!(copy["opacity"], "0.4");
    assert_eq!(copy["liveAttributes"], json!([]));
    assert_eq!(copy["hasCopyRoot"], true);
    assert_eq!(copy["liftedElements"], 0);
    assert_eq!(
        copy["rootInlineMotion"],
        json!({ "transform": "", "transition": "", "opacity": "" })
    );

    // On the third card's place, the second comes back up.
    drag.move_ghost_to(original[2].middle());
    expect_shifted(&page, [false, false, true]);

    // Past the last card no card has to make room.
    let end = original[2].bottom() + SPACE;
    drag.move_ghost_to((original[2].middle().0, end + ghost_height / 2.0));
    expect_shifted(&page, [false, false, false]);
    poll(|| (area(&page, &slot).y - end).abs() <= 3.0)
        .timeout(3_000)
        .to_be(true);

    page.mouse_up();
    let [first, second, third] = PLANNING_CARDS;
    expect_order(&page, "Planning", &[first, second, third, MOVER]);
    expect(&page.locator(ANY_GAP))
        .timeout(3_000)
        .to_have_count(0);
}

/// The drag library tells of a move only when the nearest card is another one. Where the cards are taller than the ghost, the slot
/// changes some pixels before that. The ghost is held right there.
fn gap_follows_over_one_card() {
    let page = launch();
    let [first, second, _] = planning_areas(&page);
    let list = area(&page, &format!("{PLANNING} [data-swimlane-task-list]"));
    let mut drag = Drag::pick_up(&page, &card(MOVER));
    let ghost_height = drag.ghost_height();

    // The slot changes halfway between the middles of the two slots, and the nearest card halfway between those of the two cards.
    let slot_changes = f64::midpoint(first.y, second.y) + ghost_height / 2.0;
    let card_changes = f64::midpoint(first.middle().1, second.middle().1);
    assert!(
        card_changes - slot_changes >= 4.0,
        "the Planning cards must stand taller than the dragged card"
    );
    let between = f64::midpoint(slot_changes, card_changes);
    let to_card = (between - first.middle().1).abs();
    let to_list = (between - list.middle().1).abs();
    assert!(
        to_card < to_list,
        "the lane is nearer than its first card: {to_list} and {to_card}"
    );

    drag.move_ghost_to((first.middle().0, first.y + ghost_height / 2.0));
    expect_shifted(&page, [true, true, true]);
    drag.move_ghost_to((first.middle().0, between));
    expect_shifted(&page, [false, true, true]);

    page.mouse_up();
    expect_order(&page, "Planning", &LANDED_SECOND);
}

fn drop_lands_in_the_gap() {
    let page = launch();
    hold_over_second_card(&page);
    page.mouse_up();
    expect_order(&page, "Planning", &LANDED_SECOND);
}

/// The left upper corners of Planning's cards in one frame, in tenths of a pixel.
type Frame = Vec<(f64, f64)>;

/// Begins to look at Planning's cards in each frame. `sampled` has what it saw.
#[track_caller]
fn start_sampling(page: &Page, frames: u32) {
    page.evaluate_with(
        r#"({ ids, count }) => {
          window.__cardFrames = new Promise((resolve) => {
            const frames = [];
            const look = () => {
              frames.push(ids.map((id) => {
                const card = document.querySelector(`[data-swimlane-task-list] [data-task-id="${id}"]`);
                const place = card.getBoundingClientRect();
                return [Math.round(place.left * 10) / 10, Math.round(place.top * 10) / 10];
              }));
              if (frames.length < count) requestAnimationFrame(look);
              else resolve(frames);
            };
            requestAnimationFrame(look);
          });
        }"#,
        json!({ "ids": PLANNING_CARDS, "count": frames }),
    );
}

#[track_caller]
fn sampled(page: &Page) -> Vec<Frame> {
    page.read("() => window.__cardFrames", ())
}

#[track_caller]
fn sample_frames(page: &Page, frames: u32) -> Vec<Frame> {
    start_sampling(page, frames);
    sampled(page)
}

/// Waits until no card has moved for six frames.
#[track_caller]
fn wait_for_cards_at_rest(page: &Page) {
    let is_at_rest = || {
        let frames = sample_frames(page, 6);
        frames.iter().all(|frame| *frame == frames[0])
    };
    poll(is_at_rest).timeout(3_000).to_be(true);
}

fn still_at_the_boundary() {
    let page = launch();
    let original = planning_areas(&page);
    let column = area(&page, PLANNING);
    let mut drag = Drag::pick_up(&page, &card(MOVER));
    // Just inside the left edge of the column, where the nearest column could change back and forth.
    drag.move_ghost_to((column.x + 12.0, original[1].middle().1));
    expect_shifted(&page, [false, true, true]);
    wait_for_cards_at_rest(&page);

    let held = sample_frames(&page, 30);
    for frame in &held {
        assert_eq!(*frame, held[0], "a card moved under a still ghost");
    }

    // Small moves inside the same slot move nothing either.
    start_sampling(&page, 30);
    let (x, y) = drag.pointer;
    for offset in [3.0, -3.0, 5.0, -5.0, 0.0] {
        page.mouse_move_in(x + offset, y + offset, 2);
    }
    for frame in sampled(&page) {
        assert_eq!(frame, held[0], "a card moved inside one slot");
    }
    page.press("Escape");
}

/// A frame after the button was let go.
#[derive(Deserialize)]
struct Handoff {
    /// The upper edges of Planning's cards.
    tops: Vec<f64>,
    landed: bool,
    #[serde(rename = "slotVisible")]
    is_slot_visible: bool,
}

/// The places of the parted cards in the new list are where the gap had put them. So they stay where they are, from the drop on.
fn no_jump_after_the_drop() {
    let page = launch();
    hold_over_second_card(&page);
    wait_for_cards_at_rest(&page);
    let parted = sample_frames(&page, 1).remove(0);

    page.evaluate_with(
        r#"({ ids, mover }) => {
          window.__handoff = new Promise((resolve) => {
            const inPlanning = (selector) => document.querySelector(`[data-swimlane-name="Planning"] ${selector}`) !== null;
            const topOf = (id) => document
              .querySelector(`[data-swimlane-task-list] [data-task-id="${id}"]`).getBoundingClientRect().top;
            const frames = [];
            const startedAt = performance.now();
            const look = () => {
              frames.push({
                tops: ids.map(topOf),
                landed: inPlanning(`[data-swimlane-task-list] [data-task-id="${mover}"]`),
                slotVisible: inPlanning('[data-drop-slot][data-visible]'),
              });
              if (performance.now() - startedAt < 500) requestAnimationFrame(look);
              else resolve(frames);
            };
            requestAnimationFrame(look);
          });
        }"#,
        json!({ "ids": PLANNING_CARDS, "mover": MOVER }),
    );
    page.mouse_up();
    let frames: Vec<Handoff> = page.read("() => window.__handoff", ());

    assert!(
        frames.iter().any(|frame| frame.landed),
        "no frame shows the card in Planning"
    );
    for (index, (_, before)) in parted.iter().enumerate() {
        let moves = frames
            .iter()
            .map(|frame| (frame.tops[index] - before).abs());
        let most = moves.fold(0.0, f64::max);
        assert!(
            most <= 2.0,
            "card {index} moved {most} px in a frame after the drop"
        );
    }
    assert!(
        !frames
            .iter()
            .any(|frame| frame.landed && frame.is_slot_visible),
        "the slot was there beside the card that had landed"
    );
    expect_order(&page, "Planning", &LANDED_SECOND);
}

fn done_escape_and_empty() {
    let page = launch();
    let original = planning_areas(&page);
    let mut drag = Drag::pick_up(&page, &card(MOVER));

    let list = drag.move_ghost_to_executing();
    expect(&page.locator(&format!("{EXECUTING} {SLOT}")))
        .timeout(3_000)
        .to_have_count(1);
    let slot = area(&page, &format!("{EXECUTING} [data-drop-slot]"));
    let from_the_top = slot.y - list.y;
    assert!(
        (from_the_top - SPACE).abs() <= 3.0,
        "the slot is {from_the_top} px below the top of the list"
    );
    expect(&page.locator("[data-drop-shift]")).to_have_count(0);

    drag.move_ghost_to(area(&page, "[data-done-drop-zone]").middle());
    expect(&page.locator(ANY_GAP))
        .timeout(3_000)
        .to_have_count(0);

    drag.move_ghost_to(original[1].middle());
    expect_shifted(&page, [false, true, true]);
    page.press("Escape");
    expect(&page.locator(GHOST)).timeout(3_000).to_have_count(0);
    expect(&page.locator(ANY_GAP))
        .timeout(3_000)
        .to_have_count(0);
    assert_eq!(lane_order(&page, "Planning"), PLANNING_CARDS);
    // A slot that is only transparent still takes room, and a nearly full lane keeps its scrollbar for it.
    let displays: Vec<String> = page.read(
        "() => [...document.querySelectorAll('[data-drop-slot]')].map((slot) => getComputedStyle(slot).display)",
        (),
    );
    assert!(!displays.is_empty(), "the board has no slot at all");
    assert!(
        displays.iter().all(|display| display == "none"),
        "a slot still takes room: {displays:?}"
    );
}

/// Drags the card out of Done to where Planning's first card is, until all three have made room. The ghost is the whole card and
/// taller than its row in Done, so it is measured once it is there.
#[track_caller]
fn hold_archived_over_first_card(page: &Page) {
    page.locator(ARCHIVED_CARD).wait_visible(10_000);
    let [first, ..] = planning_areas(page);
    let mut drag = Drag::pick_up(page, ARCHIVED_CARD);
    let height = drag.ghost_height();
    drag.move_ghost_to((first.middle().0, first.y + height / 2.0));
    expect_shifted(page, [true, true, true]);
}

#[track_caller]
fn expect_archived_first(page: &Page) {
    let [first, second, third] = PLANNING_CARDS;
    expect_order(page, "Planning", &[ARCHIVED, first, second, third]);
}

fn restored_in_the_gap() {
    let page = launch();
    hold_archived_over_first_card(&page);
    page.mouse_up();
    expect_archived_first(&page);
}

/// Done shows its cards also where the filter hides them on the board. Such a card lands in the lane and is never drawn there, so no
/// card takes the place of the gap. It has to close by itself, and not only after the second that the app waits at most.
fn hidden_by_the_filter() {
    let page = launch();
    page.evaluate(with_board!("board.setBoardSearchQuery('Planning');"));
    hold_archived_over_first_card(&page);

    let released = Instant::now();
    page.mouse_up();
    expect(&page.locator(ANY_GAP))
        .timeout(3_000)
        .to_have_count(0);
    let took = released.elapsed().as_millis();
    assert!(took < 700, "the gap waited for the 1s fallback: {took} ms");
    expect_archived_first(&page);
    expect(&page.locator(&format!(r#"{PLANNING} [data-task-id="{ARCHIVED}"]"#))).to_have_count(0);
}

fn on_to_the_next_column() {
    let page = launch();
    let planning_slot = page.locator(&format!("{PLANNING} {SLOT}"));
    let (mut drag, _) = hold_over_second_card(&page);
    expect(&planning_slot).timeout(3_000).to_have_count(1);
    let residue = gap_residue(&page, Some("Planning"));
    let size_of_the_gap = format!("Planning/{}: inline --drop-gap", PLANNING_CARDS[1]);
    assert!(
        residue.contains(&size_of_the_gap),
        "the open gap is only {residue:?}"
    );

    // Executing is the next column, so the ghost comes over nothing else on its way.
    drag.move_ghost_to_executing();
    // Its slot shows that the drag has arrived. Only after that Planning can be asked whether it closed.
    expect(&page.locator(&format!("{EXECUTING} {SLOT}")))
        .timeout(3_000)
        .to_have_count(1);
    expect(&planning_slot).timeout(3_000).to_have_count(0);
    expect_shifted(&page, [false, false, false]);
    assert_eq!(gap_residue(&page, Some("Planning")), NOTHING);

    page.mouse_up();
    expect_order(&page, "Executing", &[MOVER]);
    assert_eq!(lane_order(&page, "Planning"), PLANNING_CARDS);
}

/// Drops the mover in front of Planning's second card while the time of the page stands still. The app holds the parted cards for
/// 50 ms after a drop, and so this hold stays until the test lets the time go on.
#[track_caller]
fn drop_with_time_standing_still(page: &Page) {
    hold_over_second_card(page);
    let now: i64 = page.read("() => Date.now()", ());
    page.pause_clock_at(now + 1_000);
    page.mouse_up();
    expect_order(page, "Planning", &LANDED_SECOND);
}

/// Waits until the two cards that had made room are held.
#[track_caller]
fn expect_held(page: &Page) {
    poll(|| cards_with(page, "data-drop-settle", &LANDED_SECOND))
        .timeout(3_000)
        .to_be([false, false, true, true]);
}

fn hold_is_released() {
    let page = launch_with_clock();
    drop_with_time_standing_still(&page);
    // This is what the release has to take away.
    expect_held(&page);
    assert_eq!(shifted(&page), [false, false, false]);
    let [_, second, third] = PLANNING_CARDS;
    assert_eq!(
        gap_residue(&page, Some("Planning")),
        [
            format!("Planning/{second}: data-drop-settle"),
            format!("Planning/{third}: data-drop-settle"),
            format!("Planning/{second}: inline --drop-gap"),
            format!("Planning/{third}: inline --drop-gap"),
        ]
    );

    page.resume_clock();
    expect_no_residue(&page);
}

fn drag_inside_the_hold() {
    let page = launch_with_clock();
    drop_with_time_standing_still(&page);
    expect_held(&page);
    // The animation of the drop is the browser's own and goes on while the page's time stands still.
    expect(&page.locator(GHOST)).timeout(3_000).to_have_count(0);

    let mut drag = Drag::pick_up(&page, &card(PLANNING_CARDS[0]));
    // Read once and with the time still, so that only the new drag can have taken the hold away.
    assert_eq!(gap_residue(&page, None), NOTHING);
    page.resume_clock();

    let height = drag.ghost_height();
    let other = area(&page, &card(TODO_OTHER));
    drag.move_ghost_to((other.middle().0, other.y + height / 2.0));
    poll(|| cards_with(&page, "data-drop-shift", &[TODO_OTHER]))
        .timeout(3_000)
        .to_be([true]);
    expect(&page.locator(&format!("{TODO} {SLOT}")))
        .timeout(3_000)
        .to_have_count(1);
    assert_eq!(gap_residue(&page, Some("Planning")), NOTHING);

    page.mouse_up();
    expect_order(&page, "To Do", &[PLANNING_CARDS[0], TODO_OTHER]);
}

/// The page shows the card in Planning before the core has answered, and takes it back when the core says no.
fn rejected_move() {
    let page = launch();
    hold_over_second_card(&page);
    page.evaluate("() => { window.__mockTaskMoveThrow = 'Working tree is dirty'; }");
    page.mouse_up();

    let failure = page
        .get_by_test_id("toast")
        .having_text("Couldn't move task");
    expect(&failure).timeout(3_000).to_be_visible();
    expect(&failure.get_by_test_id("toast-body")).to_have_text("Working tree is dirty.");
    expect_order(&page, "Planning", &PLANNING_CARDS);
    poll(|| lane_order(&page, "To Do"))
        .timeout(3_000)
        .until(|order| order.iter().any(|id| id == MOVER));
    poll(|| gap_residue(&page, None))
        .timeout(2_500)
        .to_be(NOTHING);
}

/// A card of a running workflow that stands still can go to any column but To Do. The board asks for that as the ghost comes over a
/// column, and shows no gap where the drop would be refused.
fn refused_by_the_workflow() {
    let page = seeded(USUAL_POSITIONS, true);
    show_board(&page);
    let held = card(PLANNING_CARDS[0]);
    // With its strip on the card, the board knows the workflow.
    page.locator(&format!(r#"{held} [data-testid="workflow-card-strip"]"#))
        .wait_visible(10_000);
    let first = area(&page, &card(MOVER));
    let mut drag = Drag::pick_up(&page, &held);
    let over_todo = (first.middle().0, first.y + drag.ghost_height() / 2.0);

    // The highlight shows that the board has asked. That no gap came can only be read after it.
    drag.move_ghost_to(over_todo);
    expect(&page.locator(&format!("{TODO}.drop-highlight")))
        .timeout(3_000)
        .to_have_count(1);
    assert_eq!(gap_residue(&page, None), NOTHING);

    // The same card does open a gap where it may go.
    drag.move_ghost_to_executing();
    expect(&page.locator(&format!("{EXECUTING} {SLOT}")))
        .timeout(3_000)
        .to_have_count(1);
    assert_eq!(gap_residue(&page, Some("To Do")), NOTHING);

    drag.move_ghost_to(over_todo);
    expect_no_residue(&page);

    page.mouse_up();
    let refusal = page
        .get_by_test_id("toast")
        .having_text("Pause the workflow to move tasks.");
    expect(&refusal).timeout(3_000).to_be_visible();
    expect_order(&page, "Planning", &PLANNING_CARDS);
    expect_no_residue(&page);
}

/// Waits until Planning is drawn in this order.
#[track_caller]
fn expect_drawn(page: &Page, wanted: &[&str]) {
    poll(|| drawn_order(page))
        .timeout(3_000)
        .to_be(json!(wanted));
}

#[track_caller]
fn expect_core_order(page: &Page, wanted: &[&str]) {
    poll(|| core_order(page)).timeout(3_000).to_be(wanted);
}

/// Drops the mover into a lane whose positions have gaps. `place` gives the middle of the ghost from the last card and its own height.
#[track_caller]
fn drop_among_gaps(place: fn(Area, f64) -> f64, parted: [bool; 3], landed: &[&str]) {
    let page = launch_at(POSITIONS_WITH_GAPS);
    let [.., last] = planning_areas(&page);
    let positions: Vec<i64> = core_tasks(&page)
        .into_iter()
        .map(|(_, position)| position)
        .collect();
    assert_eq!(positions, POSITIONS_WITH_GAPS);

    let mut drag = Drag::pick_up(&page, &card(MOVER));
    let height = drag.ghost_height();
    drag.move_ghost_to((last.middle().0, place(last, height)));
    expect_shifted(&page, parted);
    expect(&page.locator(&format!("{PLANNING} {SLOT}")))
        .timeout(3_000)
        .to_have_count(1);

    page.mouse_up();
    // The core first. Once it has moved the task, the page loads its tasks again, and that could change the order.
    expect_core_order(&page, landed);
    expect_order(&page, "Planning", landed);
    expect_drawn(&page, landed);
    expect_no_residue(&page);
    // The same after the hold is gone.
    assert_eq!(drawn_order(&page), json!(landed));
    assert_eq!(core_order(&page), landed);
}

fn positions_with_gaps_before_the_third() {
    let [first, second, third] = PLANNING_CARDS;
    drop_among_gaps(
        |last, _| last.middle().1,
        [false, false, true],
        &[first, second, MOVER, third],
    );
}

fn past_the_end(last: Area, height: f64) -> f64 {
    last.bottom() + SPACE + height / 2.0
}

fn positions_with_gaps_past_the_last() {
    let [first, second, third] = PLANNING_CARDS;
    drop_among_gaps(
        past_the_end,
        [false, false, false],
        &[first, second, third, MOVER],
    );
}

/// The answer of the core is held back, so that the place the page chose by itself can be seen.
fn restored_to_the_end() {
    let page = launch_at(POSITIONS_WITH_GAPS);
    let [.., last] = planning_areas(&page);
    page.locator(ARCHIVED_CARD).wait_visible(10_000);
    let mut drag = Drag::pick_up(&page, ARCHIVED_CARD);
    let height = drag.ghost_height();
    drag.move_ghost_to((last.middle().0, past_the_end(last, height)));
    expect_shifted(&page, [false, false, false]);
    expect(&page.locator(&format!("{PLANNING} {SLOT}")))
        .timeout(3_000)
        .to_have_count(1);

    let [first, second, third] = PLANNING_CARDS;
    let landed = [first, second, third, ARCHIVED];
    page.evaluate("() => { window.__mockTaskUnarchiveDeferred = true; }");
    page.mouse_up();
    expect_order(&page, "Planning", &landed);
    expect_drawn(&page, &landed);

    poll(|| page.evaluate("() => typeof window.__mockTaskUnarchiveResolve"))
        .timeout(3_000)
        .to_be("function");
    page.evaluate("() => { window.__mockTaskUnarchiveResolve(); }");
    expect_core_order(&page, &landed);
    expect_drawn(&page, &landed);
    expect_no_residue(&page);
}

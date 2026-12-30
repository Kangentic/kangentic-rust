//! The lines between the cards of a workflow on the board: which are drawn, how they look, and what they follow.
use kangentic_browser_page::Media;
use serde_json::{Value, json};

use super::{
    board_card, expect_links_of, expect_no_links, expect_shown, footer, keep_links, launch,
    launch_with, line, overlay, pick_up, press_on_empty_board, task,
};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;

pub fn press_clears() {
    let page = launch();
    keep_links(&page, "t413");
    expect_links_of(&page, "t413");
    expect(&line(&page, "out:t415")).to_have_count(1);
    expect(&line(&page, "out:t416")).to_have_count(1);

    press_on_empty_board(&page);
    expect_no_links(&page);
}

pub fn look_of_a_link() {
    let page = launch();
    keep_links(&page, "t414");
    expect_links_of(&page, "t414");
    let to_waiting = line(&page, "out:t417").locator("path.workflow-link-flow");
    let look = || {
        to_waiting.evaluate(
            "(element) => {
              const style = getComputedStyle(element);
              return { dash: style.strokeDasharray, animation: style.animationName };
            }",
        )
    };
    poll(look).to_be(json!({ "dash": "7px, 4px", "animation": "workflow-link-flow" }));
    expect(&to_waiting).to_have_attribute("stroke", "var(--color-accent-fg)");

    // The lines are cut off below the names of the columns, so one to a card out of view does not run over them.
    let clip = page.evaluate(
        r#"() => {
          const svg = document.querySelector('[data-testid="workflow-links-overlay"]');
          const rect = svg.querySelector('[data-testid="workflow-links-clip"]');
          const list = document.querySelector('[data-board-lanes] [data-swimlane-task-list]');
          return {
            top: Number(rect.getAttribute('y')),
            headerBottom: Math.round(list.getBoundingClientRect().top - svg.getBoundingClientRect().top),
            applied: svg.querySelector('g[clip-path]')?.getAttribute('clip-path') ?? null,
            linesInside: svg.querySelectorAll('g[clip-path] [data-testid="workflow-link-line"]').length,
          };
        }"#,
    );
    assert_eq!(clip["top"], clip["headerBottom"]);
    assert_eq!(clip["applied"], "url(#workflow-links-overlay-clip)");
    assert!(clip["linesInside"].as_u64() > Some(0), "{clip}");

    // All lines at one side of a card share one port, at the middle of its title. Only a card that gives a link, or one in To Do that takes
    // one, has a ring there. So 414, which has started, has none for the line from 412, and neither has 412, which is done.
    let (title, mut ports): (f64, Vec<(String, f64)>) = page.read(
        r#"() => {
          const svg = document.querySelector('[data-testid="workflow-links-overlay"]');
          const row = document.querySelector('[data-board-lanes] [data-task-id="t414"] [data-card-title-row]')
            .getBoundingClientRect();
          const ports = [...svg.querySelectorAll('[data-testid="workflow-link-port"]')]
            .map((port) => [port.getAttribute('data-port') ?? '', Number(port.getAttribute('cy'))]);
          return [row.top + row.height / 2 - svg.getBoundingClientRect().top, ports];
        }"#,
        (),
    );
    ports.sort_by(|one, other| one.0.cmp(&other.0));
    let names: Vec<&str> = ports.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["t414:left", "t417:right"]);
    let height = ports[0].1;
    assert!((height - title).abs() < 1.0, "{height} {title}");

    // A task that is not done yet is grey for the one that waits for it.
    page.press("Escape");
    expect_no_links(&page);
    keep_links(&page, "t418");
    let from_blocker = line(&page, "in:t417").locator("path.workflow-link-flow");
    expect(&from_blocker).to_have_attribute("stroke", "var(--color-fg-muted)");

    page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    poll(|| from_blocker.evaluate("(element) => getComputedStyle(element).animationName"))
        .to_be("none");
}

/// The lines are measured anew after a scroll, another size of the window or a change of the board. A card that grows is none of these. The
/// one that grows here is above the focused card, and has no link to it.
pub fn card_above_grows() {
    const GROWTH: f64 = 120.0;
    let page = launch();
    keep_links(&page, "t417");
    expect_links_of(&page, "t417");
    expect_shown(&page);

    // How high the port of 417 is, and the middle of its title.
    let heights = || -> Option<(f64, f64)> {
        page.read(
            r#"() => {
              const svg = document.querySelector('[data-testid="workflow-links-overlay"]');
              const port = svg?.querySelector('[data-testid="workflow-link-port"][data-port="t417:right"]');
              const row = document.querySelector('[data-board-lanes] [data-task-id="t417"] [data-card-title-row]');
              if (!svg || !port || !row) return null;
              const box = row.getBoundingClientRect();
              return [Number(port.getAttribute('cy')), box.top + box.height / 2 - svg.getBoundingClientRect().top];
            }"#,
            (),
        )
    };
    let is_at_title = |(port, title): (f64, f64)| (port - title).abs() < 1.0;
    poll(|| heights().is_some_and(is_at_title)).to_be(true);
    let (_, before) = heights().expect("417 has a port");

    // The browser scrolls by itself when a card above grows in a list that was scrolled. The lines would follow that, and this case would
    // say nothing. So it counts what else could move them.
    page.evaluate(
        "() => {
          const seen = { scroll: 0, resize: 0, boardChange: 0 };
          window.__otherReasons = seen;
          document.addEventListener('scroll', () => { seen.scroll += 1; }, true);
          window.addEventListener('resize', () => { seen.resize += 1; });
          window.__zustandStores.board.subscribe((state, previous) => {
            const lists = ['tasks', 'swimlanes', 'archivedTasks'];
            if (lists.some((list) => state[list] !== previous[list])) seen.boardChange += 1;
          });
        }",
    );
    board_card(&page, "t416").evaluate_with(
        "(card, growth) => { card.style.minHeight = `${card.getBoundingClientRect().height + growth}px`; }",
        GROWTH,
    );

    // Whether the card has gone down, and whether its port is at its title again.
    let has_followed = || {
        heights().map(|(port, title)| (title - before > GROWTH / 2.0, is_at_title((port, title))))
    };
    poll(has_followed).to_be(Some((true, true)));
    assert_eq!(
        page.evaluate("() => window.__otherReasons"),
        json!({ "scroll": 0, "resize": 0, "boardChange": 0 })
    );
}

/// Changes the tasks of the board so many times at once, and takes the lines away if `closes` says so. All of it is before the next frame.
/// Then it counts how often a card begins to be watched for its size in three frames.
#[track_caller]
fn watched_after(page: &Page, changes: u32, closes: bool) -> u32 {
    page.read(
        "async ([changes, closes]) => {
          const { observe } = ResizeObserver.prototype;
          let watched = 0;
          ResizeObserver.prototype.observe = function (target, options) {
            if (target.hasAttribute('data-task-id') && target.closest('[data-board-lanes]')) watched += 1;
            return observe.call(this, target, options);
          };
          try {
            const { board, workflow } = window.__zustandStores;
            for (let change = 0; change < changes; change += 1) board.setState({ tasks: [...board.getState().tasks] });
            if (closes) workflow.getState().clearLinks();
            for (let frame = 0; frame < 3; frame += 1) await new Promise((resolve) => requestAnimationFrame(resolve));
          } finally {
            ResizeObserver.prototype.observe = observe;
          }
          return watched;
        }",
        (changes, closes),
    )
}

pub fn cards_watched_once() {
    let page = launch();
    keep_links(&page, "t417");
    expect_shown(&page);
    let for_one = watched_after(&page, 1, false);
    assert!(for_one > 0, "a change is not noticed at all");
    assert_eq!(watched_after(&page, 6, false), for_one);
}

pub fn cards_not_watched_after_the_end() {
    let page = launch();
    // Else the lines fade out first, and are still there for a while.
    page.emulate_media(&Media {
        reduced_motion: "reduce".to_owned(),
        ..Media::default()
    });
    keep_links(&page, "t417");
    expect_shown(&page);
    let watched = watched_after(&page, 1, false);
    assert!(watched > 0, "a change is not noticed at all");
    assert_eq!(watched_after(&page, 1, true), 0);
    expect_no_links(&page);
}

pub fn drag_clears() {
    let page = launch();
    keep_links(&page, "t413");
    expect_links_of(&page, "t413");

    // The card of nobody. The lines go before it is dropped.
    board_card(&page, "t500").scroll_into_view();
    let (x, y) = pick_up(&page, "t500");
    expect_no_links(&page);
    page.mouse_move_in(x, y, 3);
    page.mouse_up();
}

pub fn implied_link() {
    let page = launch_with(|seed| {
        seed.links.push(["t413".to_owned(), "t418".to_owned()]);
    });
    keep_links(&page, "t413");
    expect_links_of(&page, "t413");
    expect(&line(&page, "out:t415")).to_have_count(1);
    expect(&line(&page, "out:t416")).to_have_count(1);
    // 418 waits for 413 through 415 already.
    expect(&line(&page, "out:t418")).to_have_count(0);
    expect(&overlay(&page).locator(r#"[data-port^="t418:"]"#)).to_have_count(0);
    // The card still counts each task that it waits for.
    expect(&footer(&page, "t418")).to_have_text("Blocked by 5 tasks...");
}

/// The list of Done is short, and fifteen tasks came there after 411 and 412.
pub fn card_out_of_the_list() {
    let page = launch_with(|seed| {
        let later = (0..15).map(|index| -> Value {
            let mut later = task(600 + index, &format!("Completed later {index}"), 6, None);
            // One more minute for each, in hours.
            later["archived_at"] = json!(f64::from(index + 1) / 60.0);
            later
        });
        seed.completed.extend(later);
    });
    expect(&board_card(&page, "t411")).to_have_count(0);
    keep_links(&page, "t413");
    expect_links_of(&page, "t413");
    expect(&line(&page, "out:t415")).to_have_count(1);
    expect(&line(&page, "out:t416")).to_have_count(1);
    expect(&line(&page, "in:t411")).to_have_count(0);
    expect(&overlay(&page).get_by_test_id("workflow-link-line")).to_have_count(2);
}

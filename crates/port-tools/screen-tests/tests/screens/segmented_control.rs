//! The row of choices where one is on, seen through its first user, the switch between board and backlog.
//!
//! It has to be as high as a `select`, because both stand in one row and each works its height out by itself. To a screen reader it
//! is one stop with arrow keys, which nobody sees when it breaks. The thumb behind the chosen option is held to cover that
//! option, and to no number of pixels, because fonts differ between computers.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::app::{computed_color, create_project, launch_page, run_id};
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::steps::and_then_always;

pub const FILE: File = File::sharing(&[
    (
        "SegmentedControl > matches the shared Select control height",
        height,
    ),
    (
        "SegmentedControl > exposes one tab stop and moves selection with arrow keys",
        arrow_keys,
    ),
    (
        "SegmentedControl > a control mounted inside an animating dialog still measures itself",
        in_a_dialog,
    ),
    (
        "SegmentedControl > an option with no ariaLabel exposes its label text as its accessible name",
        plain_name,
    ),
    (
        "SegmentedControl > the Backlog option's accessible name spells out its item count",
        counted_name,
    ),
    (
        "SegmentedControl > slides the thumb onto the selected option",
        thumb_slides,
    ),
    (
        "SegmentedControl > the Animations setting stops the thumb slide",
        no_motion,
    ),
    (
        "SegmentedControl on a fresh project > the Backlog count centers its digits' ink, which only an inner span can do",
        centered_digits,
    ),
    (
        "SegmentedControl on a fresh project > the Backlog count takes its option's text tone and wears a 1px edge, idle and selected",
        count_tone,
    ),
    (
        "SegmentedControl on a fresh project > a count changing width under the selected option moves the thumb at once, while a selection still slides",
        width_change,
    ),
]);

/// Runs a case on the page they share, and leaves the board chosen for the next one.
#[track_caller]
fn on_shared_page(case: impl FnOnce(&Page)) {
    let page = shared(|| fresh_page("Segmented Test"));
    case(&page);
    board(&page).click();
    expect(&board(&page)).to_have_attribute("aria-checked", "true");
}

/// A page with a project of its own, for a case that adds to the backlog.
#[track_caller]
fn fresh_page(name: &str) -> Page {
    let page = launch_page();
    create_project(&page, &format!("{name} {}", run_id()));
    page
}

fn group(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle-group")
}

fn board(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle-board")
}

fn backlog(page: &Page) -> Locator {
    page.get_by_test_id("view-toggle-backlog")
}

fn thumb(page: &Page) -> Locator {
    group(page).locator(".kng-segmented-thumb")
}

/// Adds items through the core and loads the list again, as the page does after a user made one.
#[track_caller]
fn create_backlog_items(page: &Page, titles: &[&str]) {
    page.evaluate_with(
        "async (titles) => {
          for (const title of titles) await window.electronAPI.backlog.create({ title });
          await window.__zustandStores.backlog.getState().loadBacklog();
        }",
        titles,
    );
}

/// Opens the settings of a column. They have a real `select`, and controls inside a dialog.
#[track_caller]
fn open_column(page: &Page, name: &str) -> Locator {
    let column = page.locator(&format!("[data-swimlane-name=\"{name}\"]"));
    column.locator(&format!("text={name}")).click();
    let dialog = page.get_by_test_id("board-manager-dialog");
    expect(&dialog).timeout(3_000).to_be_visible();
    dialog
}

#[track_caller]
fn cancel(dialog: &Locator) {
    dialog.get_by_role(&Role::named("button", "Cancel")).click();
    dialog.wait_detached(2_000);
}

fn height() {
    on_shared_page(|page| {
        let control = present(group(page).try_bounding_box(), "row of choices");
        let dialog = open_column(page, "To Do");
        let select = dialog.locator("select").first();
        expect(&select).to_be_visible();
        let select = present(select.try_bounding_box(), "select");
        // A lost padding or a fixed height moves it by 4 pixels or more. What is less comes from the fonts.
        let apart = (control.height - select.height).abs();
        assert!(apart <= 1.5, "{} against {}", control.height, select.height);
        cancel(&dialog);
    });
}

fn arrow_keys() {
    on_shared_page(|page| {
        expect(&group(page)).to_have_attribute("role", "radiogroup");
        expect(&board(page)).to_have_attribute("role", "radio");
        // Only the chosen option can be reached with Tab.
        expect(&board(page)).to_have_attribute("aria-checked", "true");
        expect(&board(page)).to_have_attribute("tabindex", "0");
        expect(&backlog(page)).to_have_attribute("tabindex", "-1");

        board(page).focus();
        page.press("ArrowRight");
        expect(&backlog(page)).to_have_attribute("aria-checked", "true");
        expect(&backlog(page)).to_have_attribute("tabindex", "0");
        expect(&board(page)).to_have_attribute("tabindex", "-1");
        // The choice is the view, and not only a mark.
        expect(&page.get_by_test_id("backlog-view")).to_be_visible();

        // After the last one comes the first.
        page.press("ArrowRight");
        expect(&board(page)).to_have_attribute("aria-checked", "true");
        page.press("End");
        expect(&backlog(page)).to_have_attribute("aria-checked", "true");
        page.press("Home");
        expect(&board(page)).to_have_attribute("aria-checked", "true");
    });
}

/// A dialog grows as it opens, and a control that measures itself then sees a smaller box. Nothing tells it when the growing is
/// over, so its thumb once stayed 2.84 pixels too narrow for as long as the dialog was open.
fn in_a_dialog() {
    on_shared_page(|page| {
        // To Do explains its conversation and has no such control.
        let dialog = open_column(page, "Planning");
        let control = dialog.get_by_test_id("column-session-target");
        expect(&control).to_be_visible();
        let drift = || {
            control.evaluate(
                r#"(node) => {
                  const row = node.firstElementChild;
                  const thumb = row?.querySelector('.kng-segmented-thumb');
                  const active = row?.querySelector('[data-selected="true"]');
                  if (!thumb || !active) return null;
                  const one = thumb.getBoundingClientRect();
                  const other = active.getBoundingClientRect();
                  return Math.max(Math.abs(one.width - other.width), Math.abs(one.left - other.left));
                }"#,
            )
        };
        poll(drift).until(|drift| drift.as_f64().is_some_and(|drift| drift < 0.5));
        cancel(&dialog);
    });
}

fn plain_name() {
    on_shared_page(|page| expect(&board(page)).to_have_attribute("aria-label", "Board"));
}

/// The number beside the word is only drawn, so the name has to say it.
fn counted_name() {
    on_shared_page(|page| {
        expect(&backlog(page)).to_have_attribute("aria-label", "Backlog");
        create_backlog_items(page, &["Alpha backlog item"]);
        expect(&backlog(page)).to_have_attribute("aria-label", "Backlog, 1 item");
        create_backlog_items(page, &["Beta backlog item", "Gamma backlog item"]);
        expect(&backlog(page)).to_have_attribute("aria-label", "Backlog, 3 items");
    });
}

fn thumb_slides() {
    on_shared_page(|page| {
        expect(&thumb(page)).to_be_attached();
        let covers = |option: &Locator| {
            poll(|| (thumb(page).try_bounding_box(), option.try_bounding_box()))
                .timeout(3_000)
                .until(|boxes| match boxes {
                    (Some(thumb), Some(option)) => {
                        thumb.width > 0.0
                            && (thumb.x - option.x).abs() <= 1.5
                            && (thumb.width - option.width).abs() <= 1.5
                    }
                    _ => false,
                });
        };
        covers(&board(page));
        backlog(page).click();
        expect(&backlog(page)).to_have_attribute("aria-checked", "true");
        covers(&backlog(page));
    });
}

/// The window never says that the system wants less motion, so the setting's class on the page is all that can stop the slide.
fn no_motion() {
    on_shared_page(|page| {
        expect(&thumb(page)).to_be_attached();
        let property =
            || thumb(page).evaluate("(node) => getComputedStyle(node).transitionProperty");
        // The thumb slides only once it has moved. Before that the property is `all`, which says nothing.
        backlog(page).click();
        expect(&backlog(page)).to_have_attribute("aria-checked", "true");
        poll(property).until(|seen| seen.as_str().is_some_and(|seen| seen.contains("transform")));
        page.evaluate("() => document.documentElement.classList.add('no-motion')");
        and_then_always(
            || poll(property).to_be("none"),
            || {
                page.evaluate("() => document.documentElement.classList.remove('no-motion')");
            },
        );
    });
}

/// The font of the system has room above its digits, which left them up to a pixel too low. `text-box` takes that room away, but
/// not on the pill itself, where the digits are bare text in a flex row.
fn centered_digits() {
    let page = fresh_page("Segmented Fresh");
    create_backlog_items(&page, &["Alpha backlog item"]);
    let digits = page.locator(r#"[data-testid="view-toggle-backlog-count"] > span"#);
    expect(&digits).to_have_text("1");
    let trim = digits.evaluate(
        "(node) => {
          const style = getComputedStyle(node);
          return {
            trim: style.getPropertyValue('text-box-trim'),
            edge: style.getPropertyValue('text-box-edge'),
          };
        }",
    );
    assert_eq!(
        trim,
        json!({ "trim": "trim-both", "edge": "cap alphabetic" })
    );
}

/// The count sets no color, so it follows its option from muted to bright. A color of its own would look right only while the
/// option is not chosen, so both are looked at.
fn count_tone() {
    let page = fresh_page("Segmented Fresh");
    create_backlog_items(&page, &["Alpha backlog item"]);
    expect(&page.get_by_test_id("view-toggle-backlog-count")).to_have_text("1");
    // Off every option, so that none has the color of one under the mouse.
    page.mouse_move(0.0, 0.0);
    expect(&board(&page)).to_have_attribute("aria-checked", "true");
    // Both colors at once, because the option changes its own over 150 ms.
    let tones = || {
        page.evaluate(
            r#"() => {
              const option = document.querySelector('[data-testid="view-toggle-backlog"]');
              const pill = document.querySelector('[data-testid="view-toggle-backlog-count"]');
              if (!option || !pill) return null;
              return {
                option: getComputedStyle(option).color,
                pill: getComputedStyle(pill).color,
                edge: getComputedStyle(pill).borderTopWidth,
              };
            }"#,
        )
    };

    let muted = computed_color(&page, "var(--color-fg-muted)");
    poll(|| tones()["option"].clone()).to_be(muted.clone());
    let idle = tones();
    assert_eq!(
        idle["pill"], idle["option"],
        "the idle count did not follow its option"
    );
    assert_eq!(idle["edge"], "1px");

    backlog(&page).click();
    expect(&backlog(&page)).to_have_attribute("aria-checked", "true");
    let selected = computed_color(&page, "var(--color-fg)");
    assert_ne!(
        selected, muted,
        "the two tones must differ, or this test cannot tell them apart"
    );
    poll(|| tones()["option"].clone()).to_be(selected);
    // The selected count follows its option.
    poll(tones).until(|tones| !tones.is_null() && tones["pill"] == tones["option"]);
    assert_eq!(tones()["edge"], "1px");
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct Thumb {
    left: f64,
    width: f64,
}

/// Where the thumb was before a change, after it, and in each frame between.
#[derive(Deserialize)]
struct Slide {
    before: Thumb,
    after: Thumb,
    samples: Vec<Thumb>,
}

/// Nobody chose anything when a count grows, and a switch of the project fills all counts at once. So the thumb takes its new
/// width without a slide. Both ways end on the same box, and only the frames between tell them apart.
fn width_change() {
    let page = fresh_page("Segmented Fresh");
    backlog(&page).click();
    expect(&backlog(&page)).to_have_attribute("aria-checked", "true");
    let start_sampling = || {
        page.evaluate(
            r#"() => {
              const thumb = document.querySelector('[data-testid="view-toggle-group"] .kng-segmented-thumb');
              if (!thumb) throw new Error('thumb not found');
              const read = () => {
                const rect = thumb.getBoundingClientRect();
                return { left: rect.left, width: rect.width };
              };
              const sampler = { before: read(), samples: [], read, sampling: true };
              const tick = () => {
                if (!sampler.sampling) return;
                sampler.samples.push(read());
                requestAnimationFrame(tick);
              };
              requestAnimationFrame(tick);
              window.__thumbSampler = sampler;
            }"#,
        );
    };
    let stop_sampling = || -> Slide {
        page.read(
            "async () => {
              const sampler = window.__thumbSampler;
              await new Promise((resolve) => setTimeout(resolve, 400));
              sampler.sampling = false;
              return { before: sampler.before, after: sampler.read(), samples: sampler.samples };
            }",
            Value::Null,
        )
    };

    // The slide onto Backlog has to be over first.
    let covers = || {
        page.evaluate(
            r#"() => {
              const thumb = document.querySelector('[data-testid="view-toggle-group"] .kng-segmented-thumb');
              const option = document.querySelector('[data-testid="view-toggle-backlog"]');
              if (!thumb || !option) return false;
              const one = thumb.getBoundingClientRect();
              const other = option.getBoundingClientRect();
              return Math.abs(one.left - other.left) < 0.5 && Math.abs(one.width - other.width) < 0.5;
            }"#,
        )
    };
    poll(covers).to_be(true);
    start_sampling();
    create_backlog_items(&page, &["Widens the count"]);
    let Slide {
        before,
        after,
        samples,
    } = stop_sampling();
    assert!(
        after.width - before.width > 8.0,
        "the count did not widen the option"
    );
    let between: Vec<Thumb> = samples
        .into_iter()
        .filter(|seen| seen.width > before.width + 0.5 && seen.width < after.width - 0.5)
        .collect();
    assert!(
        between.is_empty(),
        "the thumb animated to a width it only changed because a count did: {between:?}"
    );

    // The same look does see a slide.
    start_sampling();
    board(&page).click();
    let Slide {
        before,
        after,
        samples,
    } = stop_sampling();
    let (low, high) = (before.left.min(after.left), before.left.max(after.left));
    assert!(
        samples
            .iter()
            .any(|seen| seen.left > low + 0.5 && seen.left < high - 0.5)
    );
}

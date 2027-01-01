//! A canvas board's own tab with Fit, Copy and Play, and the place a canvas keeps across a version. 0.74.0 has no such tab. Without
//! these, a button jumps as it lights, a fit cannot be undone, a press on Fit draws a mark, or the board being read goes to the end of
//! the canvas with the view following it. The live board with a tool on is in `artifact_viewer_live_board_rust_only.rs`.
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_browser_page::Route;
use serde_json::{Value, json};

use crate::canvas_page::{
    Board, INSETS_BOTTOM, INSETS_TOP, board_named, board_page, box_of, bring_to, call, events,
    kinds, load_viewer, number, open_canvas, request, show, view,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "Play keeps its word and its width, and lights on the live board alone",
        play_and_its_light,
    ),
    (
        "Fit zooms to its board, follows the window, and a second press goes back",
        fit_and_back,
    ),
    (
        "a board's Fit holds across new versions, and a second press still returns to the board that was being read",
        fit_across_versions,
    ),
    (
        "a fit past the canvas's edge stays there: under a wheel that moves nothing, and when the canvas is opened again",
        fit_past_the_edge,
    ),
    (
        "a tall board's side tab keeps its words, and a board mostly panned away keeps only its icons",
        words_and_icons,
    ),
    (
        "a narrow header drops the buttons' words first, then cuts the title, then keeps the chip's mark alone",
        narrow_header,
    ),
    (
        "with Draw or Select on, Fit, Copy and Play each work on the first press and mark nothing",
        buttons_under_a_tool,
    ),
    (
        "the board being read holds still, and when it was settled the next one takes its spot",
        place_across_a_version,
    ),
]);

const LEAVE: &str = "Leave this board";

#[track_caller]
fn open(versions: Vec<(u32, Vec<Board>)>) -> Page {
    open_canvas(&Open::default(), versions)
}

#[track_caller]
fn set_tool(page: &Page, tool: &str) {
    call(page, "setTool", &json!([tool]));
}

#[track_caller]
fn zoom(page: &Page) -> f64 {
    number(&view(page), "zoom")
}

#[track_caller]
fn fit_board(page: &Page) -> Value {
    view(page)["fitBoard"].clone()
}

#[track_caller]
fn lit_fits(page: &Page) -> Locator {
    page.locator(".board-fit[aria-pressed=\"true\"]")
}

/// Puts the focus on the board's Copy and goes on to Play by the keyboard, so that the tip of Play shows.
#[track_caller]
fn tab_to_play(page: &Page, title: &str) {
    board_named(page, title).locator(".board-copy").focus();
    page.press("Tab");
}

fn play_and_its_light() {
    set_timeout(30_000);
    let page = open(vec![(
        1,
        vec![
            Board::new("one.html", "First", 600),
            Board::new("two.html", "Second", 600),
        ],
    )]);
    let first = board_named(&page, "First").locator(".board-play");
    let second = board_named(&page, "Second").locator(".board-play");
    expect(&board_named(&page, "First").locator(".board-action"))
        .to_have_texts(&["Fit", "Copy", "Play"]);
    let still = box_of(&first);

    first.click();
    expect(&first).to_have_attribute("aria-pressed", "true");
    expect(&first).to_have_text("Play");
    let live = box_of(&first);
    assert!((live.width - still.width).abs() < 0.5, "{live:?} {still:?}");
    assert!((live.x - still.x).abs() < 0.5, "{live:?} {still:?}");

    // Pressing Play on another board moves the light there.
    second.click();
    expect(&second).to_have_attribute("aria-pressed", "true");
    expect(&first).to_have_attribute("aria-pressed", "false");

    // Live with a tool lit, its tip names no key, and Escape closes the tip alone.
    let tip = page.locator(".viewer-tip");
    let keys = tip.locator("kbd");
    set_tool(&page, "draw");
    tab_to_play(&page, "Second");
    expect(&tip).to_have_text(LEAVE);
    expect(&keys).to_have_count(0);
    // The chip comes and goes with the tool while the tip shows.
    set_tool(&page, "none");
    expect(&keys).to_have_text("Esc");
    set_tool(&page, "select");
    expect(&tip).to_have_text(LEAVE);
    expect(&keys).to_have_count(0);

    events(&page);
    page.press("Escape");
    expect(&tip).to_have_count(0);
    expect(&second).to_have_attribute("aria-pressed", "true");
    page.press("Escape");
    // One event for two presses, because the first closed the tip and went no further.
    assert_eq!(kinds(&events(&page)), ["escape"]);
    expect(&second).to_have_attribute("aria-pressed", "true");

    // Live under the Timeline, its tip names no key either, and Escape closes the tip before the Timeline.
    set_tool(&page, "none");
    call(&page, "setViewOnly", &json!([true]));
    tab_to_play(&page, "Second");
    expect(&tip).to_have_text(LEAVE);
    expect(&keys).to_have_count(0);
    page.press("Escape");
    expect(&tip).to_have_count(0);
    page.press("Escape");
    assert_eq!(
        events(&page),
        [json!({ "type": "viewKey", "key": "escape" })]
    );
    expect(&second).to_have_attribute("aria-pressed", "true");
    call(&page, "setViewOnly", &json!([false]));

    // Live, its tip says how to leave, and one Escape closes the tip and leaves.
    tab_to_play(&page, "Second");
    expect(&tip).to_contain_text(LEAVE);
    expect(&keys).to_have_text("Esc");
    page.press("Escape");
    expect(&tip).to_have_count(0);
    expect(&second).to_have_attribute("aria-pressed", "false");
}

/// One press of the mouse where it is, as the `nth` of a row of clicks.
#[track_caller]
fn press_as(page: &Page, x: f64, y: f64, nth: u32) {
    for (what, held) in [("mousePressed", 1), ("mouseReleased", 0)] {
        let event = json!({ "type": what, "button": "left", "buttons": held, "x": x, "y": y, "clickCount": nth });
        page.send("Input.dispatchMouseEvent", event);
    }
}

fn fit_and_back() {
    set_timeout(60_000);
    let page = open(vec![(
        1,
        vec![
            Board::new("small.html", "Small", 240).tall(80),
            Board::new("wide.html", "Wide", 900).tall(300),
            Board::new("tall.html", "Tall", 400).tall(3000),
        ],
    )]);
    // Room for 240 at 400%.
    page.set_viewport_size(1400, 900);
    call(&page, "reset", &json!([true]));
    let small = board_named(&page, "Small");
    let fit = small.locator(".board-fit");
    let frame = small.locator(".board-frame");
    let before = view(&page);

    // A small board grows to 400%, centered, and lights its own Fit and no other.
    fit.click();
    poll(|| zoom(&page)).to_be(4.0);
    expect(&fit).to_have_attribute("aria-pressed", "true");
    expect(&lit_fits(&page)).to_have_count(1);
    poll(|| {
        let at = box_of(&frame);
        (at.x + at.width / 2.0 - 700.0).abs()
    })
    .until(|off| *off < 3.0);
    let fitted = view(&page);
    assert_eq!(fitted["fitBoard"], "small.html", "{fitted}");
    assert!(fitted["fit"].is_null(), "{fitted}");

    // A smaller window fits it again, still lit.
    page.set_viewport_size(600, 500);
    poll(|| zoom(&page)).until(|zoom| *zoom < 4.0);
    poll(|| {
        let at = box_of(&frame);
        at.x >= 0.0 && at.x + at.width <= 600.0
    })
    .to_be(true);
    expect(&fit).to_have_attribute("aria-pressed", "true");
    page.set_viewport_size(1400, 900);
    poll(|| zoom(&page)).to_be(4.0);

    // Pressed again, the zoom and the place come back and nothing is lit.
    fit.click();
    poll(|| view(&page)).to_be(before);
    expect(&lit_fits(&page)).to_have_count(0);

    // A tall board fits its width from the top with room for its side tab, and a scroll ends the fit with no jump.
    let tall = board_named(&page, "Tall");
    let tall_fit = tall.locator(".board-fit");
    bring_to(&page, &tall, 120.0);
    tall_fit.click();
    poll(|| fit_board(&page)).to_be("tall.html");
    poll(|| box_of(&tall.locator(".board-header")).y).until(|top| *top >= INSETS_TOP - 1.0);
    expect(&tall.locator(".board-side-tab")).to_have_attribute("data-hidden", "false");
    let fitted = view(&page);
    assert_eq!(number(&fitted, "zoom"), 1.0);
    page.mouse_move(500.0, 400.0);
    page.mouse_wheel(0.0, 200.0);
    expect(&tall_fit).to_have_attribute("aria-pressed", "false");
    let scrolled = view(&page);
    assert_eq!(scrolled["x"], fitted["x"]);
    assert_eq!(number(&scrolled, "zoom"), 1.0);
    let moved = number(&fitted, "y") - number(&scrolled, "y");
    assert!((moved - 200.0).abs() < 2.0, "{moved}");

    // A canvas that opens on a fitted board is fitted to it again, and a press there goes to 100%.
    let kept = json!({ "x": 0, "y": 0, "zoom": 1, "fitBoard": "small.html" });
    show(&page, 1, Some(&kept));
    expect(&fit).to_have_attribute("aria-pressed", "true");
    poll(|| zoom(&page)).to_be(4.0);
    // It has no place before the fit to go back to.
    fit.click();
    poll(|| zoom(&page)).to_be(1.0);
    assert!(fit_board(&page).is_null());
    expect(&lit_fits(&page)).to_have_count(0);

    // A picture of a mark off screen puts the board's Fit back with the view.
    call(&page, "reset", &json!([true]));
    fit.click();
    poll(|| fit_board(&page)).to_be("small.html");
    let fitted = view(&page);
    // Far down the tall board, so the picture has to move the canvas.
    let mark = json!({ "number": 1, "board": 2, "strokes": [[{ "x": 10, "y": 2000 }, { "x": 60, "y": 2000 }]] });
    call(&page, "setMarks", &json!([[mark]]));
    assert_eq!(call(&page, "showMarks", &json!([])), true);
    assert_eq!(call(&page, "returnFromMarks", &json!([])), fitted);
    assert_eq!(view(&page), fitted);
    expect(&fit).to_have_attribute("aria-pressed", "true");
    page.set_viewport_size(600, 500);
    poll(|| zoom(&page)).until(|zoom| *zoom < 4.0);
    page.set_viewport_size(1400, 900);
    poll(|| view(&page)).to_be(fitted);
    call(&page, "setMarks", &json!([[]]));

    // Fit view ends a board's Fit, and the window then keeps Fit view.
    call(&page, "fitView", &json!([true]));
    expect(&lit_fits(&page)).to_have_count(0);
    assert!(fit_board(&page).is_null());
    let whole = view(&page);
    assert_eq!(whole["fit"], "view", "{whole}");
    page.set_viewport_size(1000, 700);
    poll(|| zoom(&page)).until(|zoom| *zoom < number(&whole, "zoom"));
    let smaller = view(&page);
    assert_eq!(smaller["fit"], "view", "{smaller}");
    assert!(smaller["fitBoard"].is_null(), "{smaller}");
    page.set_viewport_size(1400, 900);
    poll(|| view(&page)).to_be(whole);

    // A double click on Fit makes no board live, wherever the boards went under it.
    call(&page, "reset", &json!([true]));
    // The wide board's frame grows over the place its own Fit button was, so the second press is on a page.
    let wide_fit = board_named(&page, "Wide").locator(".board-fit");
    let button = box_of(&wide_fit);
    let (x, y) = button.middle();
    page.mouse_move(x, y);
    page.mouse_down();
    page.mouse_up();
    expect(&wide_fit).to_have_attribute("aria-pressed", "true");
    poll(|| {
        page.evaluate_with(
            "([x, y]) => document.elementFromPoint(x, y)?.closest('.board-frame') !== null",
            [x, y],
        )
    })
    .to_be(true);
    press_as(&page, x, y, 2);
    expect(&page.locator("section.board[data-live=\"true\"]")).to_have_count(0);

    // A Fit pressed while another still glides goes back to where that one was headed.
    call(&page, "reset", &json!([true]));
    wide_fit.click();
    let wide_view = view(&page);
    assert_eq!(wide_view["fitBoard"], "wide.html", "{wide_view}");
    // Home again with motion on. The view is already there, so nothing glides yet.
    wide_fit.click();
    call(&page, "reset", &json!([false]));
    // Both presses in one task, so the first glide cannot end between them.
    page.evaluate(
        "() => {
          const press = (title) => {
            const boards = [...document.querySelectorAll('section.board')];
            const board = boards.find((section) => section.querySelector('.board-title')?.textContent === title);
            board?.querySelector('.board-fit')?.click();
          };
          press('Wide');
          press('Small');
        }",
    );
    poll(|| zoom(&page)).to_be(4.0);
    fit.click();
    poll(|| {
        let back = view(&page);
        ["x", "y", "zoom"]
            .map(|name| (number(&back, name) - number(&wide_view, name)).abs())
            .iter()
            .sum::<f64>()
    })
    .until(|off| *off < 1.0);
}

fn versioned(name: &str, height: u32) -> Board {
    Board::new(&format!("{}.html", name.to_lowercase()), name, 600).tall(height)
}

#[track_caller]
fn height_of(page: &Page, title: &str) -> Value {
    let frame = board_named(page, title).locator("iframe");
    frame.evaluate("(frame) => frame.style.height")
}

fn fit_across_versions() {
    set_timeout(45_000);
    let third = vec![
        versioned("New", 200),
        versioned("Above", 1100),
        versioned("Read", 500),
        versioned("Below", 1200),
    ];
    let page = open(vec![
        (
            1,
            vec![
                versioned("Above", 300),
                versioned("Read", 300),
                versioned("Below", 1200),
            ],
        ),
        (
            2,
            vec![
                versioned("New", 200),
                versioned("Above", 700),
                versioned("Read", 500),
                versioned("Below", 1200),
            ],
        ),
        (3, third.clone()),
    ]);
    let title = page.locator(".board-title").having_text("Read");
    let read = page
        .locator("section.board:not([data-leaving])")
        .having(&title);
    let read_fit = read.locator(".board-fit");
    let read_top = || box_of(&read.locator(".board-frame")).y;

    // A version that resizes the board and adds one above it fits it again, still lit.
    bring_to(&page, &read, 160.0);
    read_fit.click();
    poll(|| fit_board(&page)).to_be("read.html");
    let before = zoom(&page);
    show(&page, 2, None);
    poll(|| height_of(&page, "Read")).to_be("500px");
    poll(|| height_of(&page, "Above")).to_be("700px");
    expect(&read_fit).to_have_attribute("aria-pressed", "true");
    poll(|| zoom(&page)).until(|zoom| *zoom < before);
    assert_eq!(fit_board(&page), "read.html");
    // Header and page, centered between the floating controls.
    poll(|| {
        let header = box_of(&read.locator(".board-header"));
        let frame = box_of(&read.locator(".board-frame"));
        let middle = f64::midpoint(INSETS_TOP + 24.0, 700.0 - INSETS_BOTTOM - 8.0);
        (f64::midpoint(header.y, frame.y + frame.height) - middle).abs()
    })
    .until(|off| *off < 4.0);

    // The second press puts the board back where it was on screen.
    read_fit.click();
    poll(|| (read_top() - 160.0).abs()).until(|off| *off < 2.0);
    assert_eq!(zoom(&page), 1.0);

    // A Fit pressed while the next version is still loading returns there too.
    let held: Arc<Mutex<Option<Vec<Route>>>> = Arc::new(Mutex::new(Some(Vec::new())));
    let keeper = Arc::clone(&held);
    page.route(
        |request| request.url.contains("/v3/") && request.url.ends_with(".html"),
        move |route| {
            let mut held = keeper.lock().unwrap_or_else(PoisonError::into_inner);
            match held.as_mut() {
                Some(waiting) => waiting.push(route),
                None => answer_held(&third, route),
            }
        },
    );
    let shown = call(&page, "show", &json!([request(3, None)]));
    assert_eq!(shown["ok"], true, "{shown}");
    // The version before stays drawn over the next one, which is what is being pressed.
    let still_loading = read_fit.evaluate(
        "(button) => {
          const leaving = document.querySelectorAll('section.board[data-leaving]').length;
          button.click();
          return leaving;
        }",
    );
    assert_eq!(still_loading, 4);
    let waiting = held
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_default();
    let boards = [
        versioned("New", 200),
        versioned("Above", 1100),
        versioned("Read", 500),
        versioned("Below", 1200),
    ];
    for route in waiting {
        answer_held(&boards, route);
    }
    expect(&page.locator("section.board[data-leaving]")).to_have_count(0);
    poll(|| height_of(&page, "Above")).to_be("1100px");
    poll(|| height_of(&page, "Read")).to_be("500px");
    expect(&read_fit).to_have_attribute("aria-pressed", "true");
    read_fit.click();
    poll(|| (read_top() - 160.0).abs()).until(|off| *off < 2.0);
}

/// Answers a board that was held back.
fn answer_held(boards: &[Board], route: Route) {
    let board = boards
        .iter()
        .find(|board| route.request.url.ends_with(&format!("/{}", board.file)));
    let body = board_page(board.map_or("", |board| &board.body));
    // It only fails when the page is gone, and then the case tells it.
    let _ = route.fulfill(200, "text/html; charset=utf-8", &body);
}

fn fit_past_the_edge() {
    set_timeout(45_000);
    let page = open(vec![(
        1,
        vec![
            Board::new("panorama.html", "Panorama", 3000).tall(600),
            Board::new("chip.html", "Chip", 240).tall(200),
        ],
    )]);
    let chip_fit = board_named(&page, "Chip").locator(".board-fit");
    chip_fit.click();
    poll(|| fit_board(&page)).to_be("chip.html");
    let fitted = view(&page);
    // Centering the narrow board puts the canvas right of its own left edge, which no pan reaches.
    assert!(number(&fitted, "x") > 20.0, "{fitted}");
    page.evaluate(
        "() => {
          window.wheels = 0;
          document.getElementById('canvas')?.addEventListener('wheel', () => { window.wheels += 1; });
        }",
    );
    page.mouse_move(500.0, 400.0);

    // A wheel further past the edge moves nothing and leaves the fit lit.
    page.mouse_wheel(-200.0, 0.0);
    poll(|| page.evaluate("() => window.wheels")).to_be(1);
    expect(&chip_fit).to_have_attribute("aria-pressed", "true");
    assert_eq!(view(&page), fitted);

    // A scroll ends the fit and names the board the view was put by.
    page.mouse_wheel(0.0, -40.0);
    expect(&chip_fit).to_have_attribute("aria-pressed", "false");
    let kept = view(&page);
    assert_eq!(kept["x"], fitted["x"]);
    assert_eq!(kept["restBoard"], "chip.html", "{kept}");
    assert!(kept["fitBoard"].is_null(), "{kept}");

    // Opened again it comes back there, and without the board's name it would be pulled to the edge.
    let reopened = |view_kept: &Value| {
        load_viewer(&page, "");
        show(&page, 1, Some(view_kept));
        poll(|| height_of(&page, "Chip")).to_be("200px");
        number(&view(&page), "x")
    };
    let back = reopened(&kept);
    assert!((back - number(&kept, "x")).abs() < 1.0, "{back} {kept}");
    let nameless = json!({ "x": kept["x"], "y": kept["y"], "zoom": kept["zoom"] });
    let pulled = reopened(&nameless);
    assert!(pulled <= 0.0, "{pulled}");
}

#[track_caller]
fn is_cut(title: &Locator) -> bool {
    title.evaluate("(element) => element.scrollWidth > element.clientWidth") == true
}

fn words_and_icons() {
    set_timeout(30_000);
    let options = json!([{ "label": "Compact" }, { "label": "Roomy" }]);
    let page = open(vec![(
        1,
        vec![
            Board::new(
                "receipt.html",
                "Order total and delivery summary on the cart page",
                240,
            )
            .tall(900)
            .options(options),
            Board::new("dashboard.html", "Dashboard", 1600).tall(300),
            Board::new("panorama.html", "Panorama", 3000).tall(300),
        ],
    )]);

    // The tab on the side is not in the header, so a header out of room takes nothing from it.
    let receipt = board_named(&page, "Order total");
    expect(&receipt).to_have_attribute("data-tab", "side");
    poll(|| is_cut(&receipt.locator(".board-title"))).to_be(true);
    expect(&receipt.locator(".board-actions[data-icons]")).to_have_count(0);

    // A board wider than the view, panned until little of it shows, drops the words.
    let dashboard = board_named(&page, "Dashboard");
    let icons = dashboard.locator(".board-actions[data-icons]");
    expect(&icons).to_have_count(0);
    let now = view(&page);
    let frame = dashboard.locator(".board-frame");
    let at = box_of(&frame);
    // 200 of its 1600 pixels left at the view's left edge.
    let moved = json!([{
        "x": number(&now, "x") + 200.0 - (at.x + at.width),
        "y": number(&now, "y") - at.y + 160.0,
        "zoom": 1,
    }]);
    call(&page, "setView", &moved);
    poll(|| {
        let at = box_of(&frame);
        (at.x + at.width).round()
    })
    .until(|right| *right < 202.0);
    expect(&icons).to_have_count(1);
}

fn narrow_header() {
    set_timeout(30_000);
    let options = json!([{ "label": "Compact" }, { "label": "Roomy" }]);
    let title = "Order total on the cart";
    let board = |file, width| Board::new(file, title, width).options(options.clone());
    let page = open(vec![(
        1,
        vec![
            board("roomy.html", 640),
            // Between where the words go and where the title is cut, for a wider or narrower system font.
            board("narrow.html", 360),
            board("least.html", 240),
        ],
    )]);
    let boards = page.locator("section.board");
    // For each board whether only the icons show, whether the title is cut, and whether the chip is its mark alone.
    let stages = [
        (false, false, false),
        (true, false, false),
        (true, true, true),
    ];
    for (place, (icons, cut, mark)) in stages.into_iter().enumerate() {
        let board = boards.nth(place);
        expect(&board.locator(".board-actions[data-icons]")).to_have_count(usize::from(icons));
        expect(&board.locator(".board-status[data-icon-only]")).to_have_count(usize::from(mark));
        assert_eq!(is_cut(&board.locator(".board-title")), cut, "board {place}");
        // Out of sight or not, each button still has its name, and nothing runs under the tab.
        expect(&board.get_by_role(&Role::named("button", "Fit"))).to_be_visible();
        let chip = box_of(&board.locator(".board-status"));
        let actions = box_of(&board.locator(".board-actions"));
        assert!(chip.x + chip.width <= actions.x, "{chip:?} {actions:?}");
    }

    // Copy has a tip only once its word is gone.
    let tip = page.locator(".viewer-tip");
    for (place, says) in [(0, None), (1, Some("Copy"))] {
        let board = boards.nth(place);
        board.locator(".board-fit").focus();
        page.press("Tab");
        expect(&board.locator(".board-copy")).to_be_focused();
        match says {
            Some(says) => expect(&tip).to_have_text(says),
            None => expect(&tip).to_have_count(0),
        }
        // The next button's tip shows, so tips were working.
        page.press("Tab");
        expect(&tip).to_have_text("Click and type in this board");
    }
}

fn buttons_under_a_tool() {
    set_timeout(30_000);
    let page = open(vec![(
        1,
        vec![Board::new("one.html", "First", 600).tall(200)],
    )]);
    let board = board_named(&page, "First");
    let fit = board.locator(".board-fit");
    for tool in ["draw", "select"] {
        set_tool(&page, tool);
        events(&page);
        board.locator(".board-copy").click();
        fit.click();
        expect(&fit).to_have_attribute("aria-pressed", "true");
        expect(&page.locator("#canvas")).to_have_attribute("data-tool", tool);
        board.locator(".board-play").click();
        let mut seen = Vec::new();
        poll(|| {
            seen.extend(events(&page));
            let all = kinds(&seen);
            ["copyBoard", "live"]
                .iter()
                .all(|wanted| all.iter().any(|one| one == wanted))
        })
        .to_be(true);
        let mut marks = kinds(&seen);
        marks.retain(|one| ["stroke", "pick", "pickMissed", "box"].contains(&one.as_str()));
        assert!(marks.is_empty(), "{tool}: {marks:?}");
        call(&page, "setLive", &json!([null]));
        call(&page, "reset", &json!([true]));
    }
}

/// A board with two options, picked or not yet.
fn decision(name: &str, picked: bool) -> Board {
    versioned(name, 600).options(json!([
        { "label": "Compact", "picked": picked },
        { "label": "Roomy" },
    ]))
}

#[track_caller]
fn top_of(page: &Page, name: &str) -> f64 {
    box_of(&board_named(page, name).locator(".board-frame")).y
}

fn place_across_a_version() {
    set_timeout(45_000);
    let open_one = |name| decision(name, false);
    let settled = |name| decision(name, true);
    let page = open(vec![
        (
            1,
            ["Start", "One", "Two", "Three", "Four"]
                .map(open_one)
                .to_vec(),
        ),
        (
            2,
            vec![
                open_one("Start"),
                open_one("One"),
                open_one("Three"),
                open_one("Four"),
                settled("Two"),
            ],
        ),
        (
            3,
            vec![
                open_one("Start"),
                open_one("Three"),
                open_one("Four"),
                settled("Two"),
                settled("One"),
            ],
        ),
        (
            4,
            vec![
                open_one("Start"),
                open_one("Four"),
                settled("Two"),
                settled("One"),
                settled("Three"),
            ],
        ),
        (
            5,
            vec![
                open_one("Start"),
                settled("Two"),
                settled("One"),
                settled("Three"),
                settled("Four"),
            ],
        ),
    ]);

    // Two fills most of the view and is settled: Three starts where Two did. One still shows above it, so the board at the
    // top of the view is not the one being read.
    bring_to(&page, &board_named(&page, "Two"), 160.0);
    show(&page, 2, None);
    poll(|| (top_of(&page, "Three") - 160.0).abs()).until(|off| *off < 2.0);

    // A board above it goes: Three does not move.
    show(&page, 3, None);
    poll(|| (top_of(&page, "Three") - 160.0).abs()).until(|off| *off < 2.0);

    // Three had its own Fit on and is settled: the fit ends and the zoom stays.
    board_named(&page, "Three").locator(".board-fit").click();
    poll(|| fit_board(&page)).to_be("three.html");
    expect(&page.locator("html")).to_have_attribute("data-viewer-state", "laid-out");
    // Read once the glide is over, when two reads a while apart agree.
    let mut last = 0.0;
    poll(|| {
        let previous = last;
        last = zoom(&page);
        previous == last
    })
    .pauses(&[250])
    .to_be(true);
    show(&page, 4, None);
    expect(&lit_fits(&page)).to_have_count(0);
    assert_eq!(zoom(&page), last);
    poll(|| top_of(&page, "Four")).until(|top| *top > 0.0 && *top < 350.0);

    // Four is settled while scrolled past its top: the board that takes its spot shows its title.
    call(&page, "reset", &json!([true]));
    bring_to(&page, &board_named(&page, "Four"), -200.0);
    show(&page, 5, None);
    let header_top = || box_of(&board_named(&page, "Two").locator(".board-header")).y;
    poll(header_top).until(|top| *top >= INSETS_TOP - 1.0);
    let top = header_top();
    assert!(top < INSETS_TOP + 40.0, "{top}");
}

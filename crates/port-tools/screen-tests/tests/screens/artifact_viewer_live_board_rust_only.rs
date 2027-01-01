//! A board of a canvas that is played takes clicks while Draw or Select is on. 0.74.0 has no such thing. Without these, a live form
//! cannot be filled in without turning the tool off, or one click both presses a button and marks it.
//! The board's tab is in `artifact_viewer_board_tab_rust_only.rs`.
use serde_json::{Value, json};

use crate::canvas_page::{Board, box_of, call, events, kind, kinds, number, open_canvas, view};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::{Open, Page};
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[
    (
        "a click works its buttons and fields and typing goes to the page, while a drag still marks",
        clicks_and_typing,
    ),
    (
        "Select works every kind of control once, picks what takes no click, and never both",
        every_kind_of_control,
    ),
    (
        "a button that is slow to answer its click is pressed once and not picked as well",
        slow_button,
    ),
    (
        "a board that never answers is picked where it was clicked, and a double click leaves no pick behind",
        silent_board,
    ),
]);

/// A canvas of one live board, and the events heard since the step began.
struct Live {
    page: Page,
    board: Locator,
    seen: Vec<Value>,
}

impl Live {
    /// Opens it with Select on.
    #[track_caller]
    fn with_select(how: &Open, body: &str) -> Self {
        let mut live = Self::open(how, "live.html", "Live", body);
        live.be_live("select");
        live
    }

    #[track_caller]
    fn open(how: &Open, file: &str, title: &str, body: &str) -> Self {
        let boards = vec![Board::new(file, title, 600).body(body)];
        let page = open_canvas(how, vec![(1, boards)]);
        let board = page.locator("section.board");
        Self {
            page,
            board,
            seen: Vec::new(),
        }
    }

    #[track_caller]
    fn be_live(&mut self, tool: &str) {
        call(&self.page, "setLive", &json!([0]));
        call(&self.page, "setTool", &json!([tool]));
        expect(&self.board.locator(".board-shield")).to_be_visible();
        events(&self.page);
    }

    /// Reads something in the board's own page.
    #[track_caller]
    fn inside(&self, function: &str) -> Value {
        let body = self.page.frame_locator("section.board iframe");
        body.locator("body").evaluate(function)
    }

    /// A place of the window, from a place in the board's own pixels.
    #[track_caller]
    fn spot(&self, left: f64, top: f64) -> (f64, f64) {
        let frame = box_of(&self.board.locator("iframe"));
        (frame.x + left, frame.y + top)
    }

    #[track_caller]
    fn click(&self, left: f64, top: f64) {
        let (x, y) = self.spot(left, top);
        self.page.mouse_click(x, y);
    }

    /// As many clicks in one place as a person makes in a row.
    #[track_caller]
    fn clicks(&self, left: f64, top: f64, count: u32) {
        let (x, y) = self.spot(left, top);
        self.page.mouse_move(x, y);
        for nth in 1..=count {
            for (what, held) in [("mousePressed", 1), ("mouseReleased", 0)] {
                let event = json!({ "type": what, "button": "left", "buttons": held, "x": x, "y": y, "clickCount": nth });
                self.page.send("Input.dispatchMouseEvent", event);
            }
        }
    }

    /// The marks and the tool changes heard so far. Waits for the next events when none are queued, so call it only when one is due.
    #[track_caller]
    fn marks_and_tools(&mut self) -> Vec<String> {
        self.seen.extend(events(&self.page));
        let mut all = kinds(&self.seen);
        all.retain(|one| ["stroke", "pick", "pickMissed", "box", "tool"].contains(&one.as_str()));
        all
    }

    /// Where the picks heard so far were, without those a double click took back. It waits as `marks_and_tools` does.
    #[track_caller]
    fn picks(&mut self) -> Vec<(f64, f64)> {
        self.seen.extend(events(&self.page));
        let withdrawn: Vec<&Value> = self
            .seen
            .iter()
            .filter(|event| kind(event) == "pickWithdrawn")
            .map(|event| &event["pickId"])
            .collect();
        self.seen
            .iter()
            .filter(|event| kind(event) == "pick" && !withdrawn.contains(&&event["pickId"]))
            .map(|event| (number(event, "x").round(), number(event, "y").round()))
            .collect()
    }

    /// Waits until one of the picks heard is this one.
    #[track_caller]
    fn wait_for_pick(&mut self, is_it: impl Fn(&(f64, f64)) -> bool) {
        poll(|| self.picks().iter().any(&is_it)).to_be(true);
    }

    fn count(&self, wanted: &str) -> usize {
        self.seen
            .iter()
            .filter(|event| kind(event) == wanted)
            .count()
    }
}

const FORM_BODY: &str = r#"<style>body > * { position: absolute; margin: 0; box-sizing: border-box; }</style>
<button id="add" style="left:20px;top:20px;width:120px;height:40px">Add</button>
<button id="off" disabled style="left:20px;top:80px;width:120px;height:40px">Off</button>
<input id="field" value="ab" style="left:200px;top:20px;width:200px;height:40px">
<p id="words" style="left:200px;top:80px;width:200px;height:40px">Some words</p>
<div style="left:0;top:0;width:1px;height:240px"></div>
<script>window.added = 0; document.getElementById('add').addEventListener('click', () => { window.added += 1; });</script>"#;

fn clicks_and_typing() {
    set_timeout(45_000);
    let mut form = Live::open(&Open::default(), "form.html", "Form", FORM_BODY);
    let keys = json!([{ "combos": { "draw": "1", "select": "2" }, "isMac": false }]);
    call(&form.page, "setToolKeys", &keys);
    form.be_live("select");
    let added = |form: &Live| form.inside("() => window.added");
    let value = |form: &Live| form.inside("() => document.getElementById('field').value");
    let typed = "ab12\u{65e5}\u{672c}";

    // Select: a button is pressed once for each click, and nothing is picked.
    form.click(80.0, 40.0);
    poll(|| added(&form)).to_be(1);
    form.clicks(80.0, 40.0, 3);
    poll(|| added(&form)).to_be(4);

    // A field takes the click, then what is typed, and 1 and 2 are no hotkeys there.
    form.click(380.0, 40.0);
    let focused = "() => document.hasFocus() && document.activeElement?.id";
    poll(|| form.inside(focused)).to_be("field");
    form.page.type_text("12");
    poll(|| value(&form)).to_be("ab12");
    // What an IME or the emoji panel commits comes with no key, and only to a frame the browser holds as focused.
    form.page.insert_text("\u{65e5}\u{672c}");
    poll(|| value(&form)).to_be(typed);

    // Words and a button that is off are picked, and the keyboard is the canvas's again.
    form.click(300.0, 100.0);
    // The button and the field above picked nothing, or theirs would be here first.
    poll(|| form.marks_and_tools()).to_be(vec!["pick"]);
    form.click(80.0, 100.0);
    poll(|| form.marks_and_tools()).to_be(vec!["pick", "pick"]);
    form.page.press("1");
    poll(|| form.marks_and_tools()).to_be(vec!["pick", "pick", "tool"]);
    assert_eq!(value(&form), typed);

    // Draw: a click on the button presses it, one on words does nothing, and a drag from the button is a stroke.
    call(&form.page, "setTool", &json!(["draw"]));
    form.seen.clear();
    form.click(80.0, 40.0);
    poll(|| added(&form)).to_be(5);
    form.click(300.0, 100.0);
    let (x, y) = form.spot(80.0, 40.0);
    form.page.mouse_move(x, y);
    form.page.mouse_down();
    form.page.mouse_move_in(x + 60.0, y + 50.0, 6);
    form.page.mouse_up();
    poll(|| form.marks_and_tools()).to_be(vec!["stroke"]);
    assert_eq!(added(&form), 5);
    expect(&form.board).to_have_attribute("data-live", "true");

    // Still again, a click picks the button and does not press it.
    call(&form.page, "setLive", &json!([null]));
    call(&form.page, "setTool", &json!(["select"]));
    form.seen.clear();
    form.click(80.0, 40.0);
    poll(|| form.marks_and_tools()).to_be(vec!["pick"]);
    assert_eq!(added(&form), 5);
}

const CONTROLS_BODY: &str = r#"<style>body > * { position: absolute; margin: 0; box-sizing: border-box; left: 20px; width: 160px; height: 40px; }</style>
<div id="card" style="top:20px;cursor:pointer">Card</div>
<div id="tab" role="tab" style="top:80px">Tab</div>
<label for="name" style="top:140px">Name</label>
<input id="name" style="top:140px;left:220px">
<button id="host" style="top:200px;padding:0"><x-inner style="display:block;height:36px"></x-inner></button>
<label id="off-label" for="off-box" style="top:260px">Off</label>
<input id="off-box" type="checkbox" disabled style="top:260px;left:220px;width:20px">
<p id="words" style="top:380px">Some words</p>
<script>
  document.querySelector('x-inner').attachShadow({ mode: 'open' }).innerHTML = '<span style="display:block;height:100%">Inside</span>';
  window.hits = { card: 0, tab: 0, host: 0, 'off-label': 0 };
  for (const id of ['card', 'tab', 'host', 'off-label']) document.getElementById(id).addEventListener('click', () => { window.hits[id] += 1; });
</script>"#;

fn every_kind_of_control() {
    set_timeout(45_000);
    let mut live = Live::with_select(&Open::default(), CONTROLS_BODY);
    let hits = |live: &Live, of: &str| live.inside("() => window.hits")[of].clone();
    let focused =
        |live: &Live| live.inside("() => document.hasFocus() && document.activeElement?.id");

    // A box with a pointer cursor and a tab by its role are pressed.
    live.click(100.0, 40.0);
    poll(|| hits(&live, "card")).to_be(1);
    live.click(100.0, 100.0);
    poll(|| hits(&live, "tab")).to_be(1);

    // A button whose content is drawn in a shadow root is pressed from inside of it.
    live.click(60.0, 218.0);
    poll(|| hits(&live, "host")).to_be(1);

    // A label brings the keyboard to its field.
    live.click(40.0, 160.0);
    poll(|| focused(&live)).to_be("name");

    // A double click on a field leaves it focused.
    live.click(100.0, 400.0);
    // The controls above picked nothing, or theirs would be here before this one.
    poll(|| live.picks()).to_be(vec![(100.0, 400.0)]);
    poll(|| focused(&live)).to_be(false);
    live.clicks(260.0, 160.0, 2);
    poll(|| focused(&live)).to_be("name");

    // A label of a checkbox that is off presses nothing and picks.
    live.seen.clear();
    live.click(40.0, 280.0);
    poll(|| live.picks()).to_be(vec![(40.0, 280.0)]);
    assert_eq!(hits(&live, "off-label"), 0);
}

const SLOW_BODY: &str = r#"<button id="slow" style="position:absolute;left:20px;top:20px;width:160px;height:40px">Slow</button>
<p style="position:absolute;left:20px;top:80px;margin:0">Some words</p>
<script>window.pressed = 0; document.getElementById('slow').addEventListener('click', () => {
  const until = performance.now() + 1500;
  while (performance.now() < until);
  window.pressed += 1;
});</script>"#;

fn slow_button() {
    set_timeout(45_000);
    // The app keeps a sandboxed board in a process of its own, so a busy board leaves the viewer's clock running. A browser
    // without a window keeps both in one unless it is told otherwise.
    let apart = Open {
        switches: &["--site-per-process"],
        ..Open::default()
    };
    let mut live = Live::with_select(&apart, SLOW_BODY);
    // The tests give their pages another date, and a page in a process of its own does not get it. The viewer tells the board until
    // when a press counts, so it needs the computer's date here, as in the app.
    live.page.evaluate(
        "() => {
          const real = () => Math.round(performance.timeOrigin + performance.now());
          const shift = Date.now() - real();
          Date.now = () => real() - shift;
        }",
    );
    live.page.evaluate(
        "() => {
          window.longestStall = 0;
          let last = performance.now();
          window.setInterval(() => {
            window.longestStall = Math.max(window.longestStall, performance.now() - last);
            last = performance.now();
          }, 50);
        }",
    );
    live.click(100.0, 40.0);
    poll(|| live.inside("() => window.pressed")).to_be(1);
    // Without this the board and the viewer share a thread, and the case below cannot happen.
    let stall = live.page.evaluate("() => window.longestStall");
    assert!(
        stall.as_f64().is_some_and(|stall| stall < 1000.0),
        "{stall}"
    );
    // A wrong pick would have been sent while the button ran, so it would be here before this one.
    live.click(100.0, 90.0);
    live.wait_for_pick(|pick| pick.1 == 90.0);
    assert_eq!(live.count("pick"), 1, "{:?}", live.seen);
}

/// Registered before the script the server adds, so the viewer's press never reaches that.
const SILENT_BODY: &str = r#"<div style="height:1500px">Silent</div>
<script>addEventListener('message', (event) => { if (event.data?.kngPress) event.stopImmediatePropagation(); }, true);</script>"#;

fn silent_board() {
    set_timeout(45_000);
    let mut live = Live::with_select(&Open::default(), SILENT_BODY);

    // One click gives one pick, at the board point that was clicked, though the canvas has moved since.
    let before = number(&view(&live.page), "y");
    live.click(100.0, 300.0);
    live.page.mouse_wheel(0.0, 200.0);
    poll(|| number(&view(&live.page), "y")).to_be(before - 200.0);
    poll(|| live.picks()).to_be(vec![(100.0, 300.0)]);
    // The canvas had moved before the pick was sent.
    let types = kinds(&live.seen);
    let first = |wanted: &str| types.iter().position(|one| one == wanted);
    assert!(
        first("moving").is_some() && first("moving") < first("pick"),
        "{types:?}"
    );

    // A double click leaves no pick behind.
    live.seen.clear();
    live.clicks(100.0, 350.0, 2);
    // A later click's pick is sent after any that the double click left waiting.
    live.click(300.0, 400.0);
    live.wait_for_pick(|pick| pick.0 == 300.0);
    assert_eq!(live.count("pick"), 1, "{:?}", live.seen);

    // Escape before the board answers leaves no pick behind.
    live.seen.clear();
    live.click(100.0, 350.0);
    live.page.press("Escape");
    live.click(300.0, 400.0);
    live.wait_for_pick(|pick| pick.0 == 300.0);
    assert_eq!(live.count("pick"), 1, "{:?}", live.seen);
    assert_eq!(live.count("escape"), 1, "{:?}", live.seen);
}

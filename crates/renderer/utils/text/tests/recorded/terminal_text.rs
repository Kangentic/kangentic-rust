//! The helpers of a terminal that answer from what they are given, and its clipboard.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::pty::RoundTripInput;
use kangentic_shared_types::PastedImageCapability;
use kangentic_ui_utils_board::keybindings::ClickModifiers;
use kangentic_ui_utils_board::open::FailureFields;
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::incoming_write_queue::DEFAULT_INCOMING_CHUNK;
use kangentic_ui_utils_text::page::{Frames, Timers};
use kangentic_ui_utils_text::scroll_latency_probe::{NotedStage, ScrollLatencyProbe};
use kangentic_ui_utils_text::terminal_clipboard::{
    Clipboard, ClipboardTerminal, PasteFiles, TerminalClipboard, TerminalKeyEvent, UserInterrupts,
    WriteToSession, clean_selection, decode_osc52_payload, paste_dropped_items,
    strip_osc52_sequences,
};
use kangentic_ui_utils_text::terminal_file_place::{HostFiles, TerminalFilePlace};
use kangentic_ui_utils_text::terminal_find::{
    FindDecorations, FindDirection, FindResults, TERMINAL_FIND_HIGHLIGHT_LIMIT,
    TerminalBufferReach, TerminalSearch, blend_to_opaque_hex, clear_terminal_find,
    run_terminal_find, summarize_find_results,
};
use kangentic_ui_utils_text::terminal_font::{
    AppliedTerminalFont, TERMINAL_FONT_SIZE_MAX, TERMINAL_FONT_SIZE_MIN,
    TERMINAL_LINE_HEIGHT_DEFAULT, resolve_terminal_font_size, resolve_terminal_line_height,
    terminal_font_moved,
};
use kangentic_ui_utils_text::terminal_force_collapse::{
    ForceCollapseInput, resolve_terminal_force_collapse,
};
use kangentic_ui_utils_text::terminal_query_replies::{TERMINAL_VT_EXTENSIONS, is_xtversion_query};
use kangentic_ui_utils_text::terminal_repaint_wait::{
    is_agent_finished_frame, ms_until_repaint_settles,
};
use kangentic_ui_utils_text::terminal_visibility::{
    TerminalLayer, TerminalVisibilityInput, TerminalVisibilityWindow, compute_occluded_window_ids,
    plan_terminal_visibility,
};
use kangentic_ui_utils_text::terminal_webgl::DEFAULT_RETRY_DELAYS_MS;
use kangentic_ui_utils_text::text_measure::{
    TextMeasurer, body_font_family, measure_text_width, mono_font_family,
};
use kangentic_ui_utils_text::{
    terminal_init_queue, terminal_layout_transition, terminal_repaint_wait, terminal_webgl,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cases;
use crate::page::{FakeSpawn, FakeTimers, KeptToasts, Log};

#[test]
fn reads_what_a_program_copies() {
    for case in cases("osc52-payload") {
        case.assert_returns(&decode_osc52_payload(&case.argument::<String>(0)));
    }
    for case in cases("osc52-too-long") {
        let text = decode_osc52_payload(&format!(
            "c;{}",
            "YWFh".repeat(case.argument::<usize>(0) / 4)
        ));
        case.assert_returns(&text.map(|text| text.len()));
    }
    for case in cases("osc52-stripped") {
        case.assert_returns(&strip_osc52_sequences(&case.argument::<String>(0)));
    }
}

#[test]
fn copies_a_selection_and_pastes_dropped_items() {
    for case in cases("clean-selection") {
        case.assert_returns(&clean_selection(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
    for case in cases("paste-dropped") {
        let pasted = RefCell::new(Vec::new());
        let pastes: usize = case.argument(1);
        let done = paste_dropped_items(&case.argument::<Vec<String>>(0), |text| {
            pasted.borrow_mut().push(text.to_owned());
            pasted.borrow().len() <= pastes
        });
        case.assert_returns(&json!({ "pasted": *pasted.borrow(), "done": done }));
    }
}

/// What the terminal, the clipboard and the session of one case say.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Copying {
    selection: String,
    is_pointer_over: bool,
    /// `None` for a clipboard that cannot be read.
    text: Option<String>,
    /// The text `fails` for an image that cannot be read.
    image: Option<String>,
    copy: Option<TerminalFilePlace>,
    can_write: bool,
    shell_name: Option<String>,
    session_id: Option<String>,
    releases_escape: bool,
    capability: Option<PastedImageCapability>,
}

struct FakeSession {
    setup: Copying,
    reads: Cell<u32>,
    log: Log,
}

impl ClipboardTerminal for FakeSession {
    fn columns(&self) -> usize {
        10
    }

    fn has_selection(&self) -> bool {
        !self.setup.selection.is_empty()
    }

    fn selection(&self) -> String {
        self.setup.selection.clone()
    }

    fn paste(&self, text: &str) {
        self.log.add(format!("paste {text}"));
    }
}

impl Clipboard for FakeSession {
    fn write_text(&self, text: &str) {
        self.log.add(format!("copy {text}"));
    }

    fn read_text(&self) -> LocalBoxFuture<'static, Option<String>> {
        self.reads.set(self.reads.get() + 1);
        ready(self.setup.text.clone()).boxed_local()
    }

    fn read_image(&self) -> LocalBoxFuture<'static, Option<String>> {
        ready(self.setup.image.clone().filter(|image| image != "fails")).boxed_local()
    }
}

impl HostFiles for FakeSession {
    fn copy_file_to_host(
        &self,
        _session_id: &str,
        _file_path: &str,
    ) -> LocalBoxFuture<'static, Result<Option<TerminalFilePlace>, CaughtError>> {
        ready(Ok(self.setup.copy.clone())).boxed_local()
    }
}

impl UserInterrupts for FakeSession {
    fn note_user_interrupt(&self, session_id: &str) {
        self.log.add(format!("note {session_id}"));
    }

    fn notify_user_interrupt(&self, session_id: &str) {
        self.log.add(format!("notify {session_id}"));
    }
}

#[test]
fn takes_the_keys_of_copy_and_paste() {
    for case in cases("terminal-clipboard") {
        let setup: Copying = case.argument(0);
        let log = Log::default();
        let spawn = Rc::new(FakeSpawn::default());
        let session = Rc::new(FakeSession {
            setup: setup.clone(),
            reads: Cell::new(0),
            log: log.clone(),
        });
        let written = log.clone();
        let write: WriteToSession =
            Box::new(move |data| written.add(format!("write {}", json!(data))));
        let is_pointer_over = setup.is_pointer_over;
        let capability = setup.capability.clone();
        let files = PasteFiles {
            host: Rc::clone(&session) as Rc<dyn HostFiles>,
            toasts: Rc::new(KeptToasts::default()),
            failure_fields: |error| FailureFields {
                message: error.message.clone(),
                reported: false,
            },
            platform: "win32".to_owned(),
        };
        let clipboard = TerminalClipboard {
            terminal: Rc::clone(&session) as Rc<dyn ClipboardTerminal>,
            clipboard: Rc::clone(&session) as Rc<dyn Clipboard>,
            files,
            interrupts: Rc::clone(&session) as Rc<dyn UserInterrupts>,
            spawn: Rc::clone(&spawn) as Rc<dyn Spawn>,
            on_write: setup.can_write.then_some(write),
            shell_name: setup.shell_name,
            session_id: setup.session_id,
            releases_escape: setup
                .releases_escape
                .then(|| Box::new(move || is_pointer_over) as _),
            pasted_image_capability: Rc::new(move || capability.clone()),
        };
        let press = |press: &Value| {
            let modifiers: ClickModifiers = serde_json::from_value(press.clone()).unwrap();
            let answer = clipboard.key_pressed(&TerminalKeyEvent {
                key: press["key"].as_str().unwrap().to_owned(),
                is_down: press["type"] == "keydown",
                modifiers,
            });
            // Before the work it started goes on.
            let reads = session.reads.get();
            spawn.run();
            json!({
                "toTerminal": answer.to_terminal,
                "stopPropagation": answer.stop_propagation,
                "readsSoFar": reads,
                "log": log.take(),
            })
        };
        let answers: Vec<Value> = case.argument::<Vec<Value>>(1).iter().map(press).collect();
        for data in case.argument::<Vec<String>>(2) {
            clipboard.copy_from_program(&data);
        }
        case.assert_returns(&json!({ "answers": answers, "copied": log.take() }));
    }
}

#[test]
fn words_and_colors_a_search() {
    for case in cases("find-summary") {
        let results: FindResults = case.argument(0);
        case.assert_returns(&summarize_find_results(results, case.argument(1)));
    }
    for case in cases("blend-hex") {
        let (color, background): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&blend_to_opaque_hex(&color, &background, case.argument(2)));
    }
    for case in cases("find-decorations") {
        let theme: Value = case.argument(0);
        let (warning, background) = (
            theme["warning"].as_str().unwrap(),
            theme["background"].as_str(),
        );
        let search = Search::default();
        run_terminal_find(&search, "word", case.argument(1), warning, background);
        case.assert_returns(&search.finds.take());
    }
    for case in cases("find-reach") {
        let kind: Option<String> = case.argument(0);
        let reach = kind.map(|kind| {
            TerminalBufferReach::new(kind == "alternate", case.argument(1), case.argument(2))
        });
        case.assert_returns(&reach.unwrap_or_default());
    }
}

#[derive(Default)]
struct Search {
    finds: RefCell<Vec<Value>>,
    log: Log,
}

impl TerminalSearch for Search {
    fn find(&self, query: &str, direction: FindDirection, decorations: &FindDecorations) {
        let find = json!([direction, query, { "decorations": decorations }]);
        self.finds.borrow_mut().push(find);
    }

    fn dispose(self: Box<Self>) {
        self.log.add("dispose");
    }
}

/// From `tests/unit/terminal-find-actions.test.ts`: the search goes with the selection it made.
#[test]
fn clearing_a_search_ends_it_and_its_selection() {
    let log = Log::default();
    let search = Box::new(Search {
        log: log.clone(),
        ..Search::default()
    });
    clear_terminal_find(Some(|| log.add("clear selection")), Some(search));
    assert_eq!(log.take(), ["dispose", "clear selection"]);
}

#[test]
fn settles_the_font_of_a_terminal() {
    for case in cases("font-moved") {
        let previous: Option<AppliedTerminalFont> = case.argument(0);
        let family: String = case.argument(1);
        case.assert_returns(&terminal_font_moved(
            previous.as_ref(),
            &family,
            case.argument(2),
        ));
    }
    for case in cases("font-size") {
        let platform: String = case.argument(0);
        let configured: Option<f64> = case.argument(1);
        let size = resolve_terminal_font_size(configured, &platform);
        let height = resolve_terminal_line_height(configured);
        case.assert_returns(&[size, height].map(shown));
    }
}

/// A number as JSON writes it in JavaScript, where a whole one has no decimal point.
fn shown(number: f64) -> Value {
    serde_json::from_str(&number.to_string()).unwrap()
}

#[test]
fn says_why_the_panel_is_held_closed() {
    for case in cases("force-collapse") {
        let input: ForceCollapseInput = case.argument(0);
        let reason = resolve_terminal_force_collapse(&input);
        case.assert_returns(&json!({
            "reason": reason,
            "detached": input.counts.is_every_session_detached(),
            "noHeight": reason.is_some_and(kangentic_ui_utils_text::terminal_force_collapse::TerminalForceCollapse::takes_no_height),
            "collapsed": reason.is_some(),
        }));
    }
}

#[test]
fn answers_no_question_about_the_terminal() {
    for case in cases("query-replies") {
        let handled = json!({ "id": { "prefix": ">", "final": "q" }, "swallowed": is_xtversion_query(Some('>'), "", 'q') });
        case.assert_returns(&json!({ "extensions": TERMINAL_VT_EXTENSIONS, "handled": handled }));
    }
    assert!(!is_xtversion_query(None, "", 'q'));
    assert!(!is_xtversion_query(Some('>'), " ", 'q'));
    assert!(!is_xtversion_query(Some('>'), "", 'c'));
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedWindow {
    window_id: String,
    session_id: Option<String>,
    has_terminal: bool,
    state: String,
    z_index: i32,
    order_index: i32,
    layer: TerminalLayer,
}

#[test]
fn plans_which_terminals_are_drawn_and_how() {
    for case in cases("terminal-visibility") {
        let input: Value = case.argument(0);
        let windows: Vec<RecordedWindow> =
            serde_json::from_value(input["windows"].clone()).unwrap();
        let window = |window: RecordedWindow| TerminalVisibilityWindow {
            window_id: window.window_id,
            session_id: window.session_id,
            has_terminal: window.has_terminal,
            is_maximized: window.state == "maximized",
            z_index: window.z_index,
            order_index: window.order_index,
            layer: window.layer,
        };
        let input = TerminalVisibilityInput {
            board_layer_parked: input["boardLayerParked"] == true,
            windows: windows.into_iter().map(window).collect(),
            panel_session_id: input["panelSessionId"].as_str().map(str::to_owned),
            webgl_budget: serde_json::from_value(input["webglBudget"].clone()).unwrap(),
        };
        let occluded = compute_occluded_window_ids(&input.windows);
        case.assert_returns(
            &json!({ "occluded": occluded, "plan": plan_terminal_visibility(&input) }),
        );
    }
}

#[test]
fn times_the_agents_frame() {
    for case in cases("repaint-settles") {
        let settles = ms_until_repaint_settles(
            case.argument(0),
            case.argument(1),
            case.argument(2),
            case.argument(3),
        );
        case.assert_returns(&shown(settles));
    }
    for case in cases("agent-finished-frame") {
        case.assert_returns(&is_agent_finished_frame(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
}

#[test]
fn keeps_the_originals_numbers() {
    for case in cases("terminal-constants") {
        #[expect(clippy::cast_precision_loss, reason = "small numbers")]
        let chunk = DEFAULT_INCOMING_CHUNK as f64;
        #[expect(clippy::cast_precision_loss, reason = "small numbers")]
        let budget = terminal_webgl::WEBGL_ATTACH_BUDGET as f64;
        case.assert_returns(&json!({
            "AGENT_FRAME_EARLIEST_MS": shown(terminal_repaint_wait::AGENT_FRAME_EARLIEST_MS),
            "AGENT_FRAME_SETTLE_MS": shown(terminal_repaint_wait::AGENT_FRAME_SETTLE_MS),
            "DEFAULT_INCOMING_CHUNK": shown(chunk),
            "ECHO_SETTLE_MS": shown(terminal_init_queue::ECHO_SETTLE_MS),
            "LAYOUT_LANDING_CAP_MS": shown(terminal_layout_transition::LAYOUT_LANDING_CAP_MS),
            "LAYOUT_LANDING_IDLE_MS": shown(terminal_layout_transition::LAYOUT_LANDING_IDLE_MS),
            "LAYOUT_LANDING_MIN_FRAMES": terminal_layout_transition::LAYOUT_LANDING_MIN_FRAMES,
            "LAYOUT_LANDING_MIN_MS": shown(terminal_layout_transition::LAYOUT_LANDING_MIN_MS),
            "LAYOUT_LANDING_STARVED_CAP_MS": shown(terminal_layout_transition::LAYOUT_LANDING_STARVED_CAP_MS),
            "LAYOUT_SCOPE_ATTRIBUTE": terminal_layout_transition::LAYOUT_SCOPE_ATTRIBUTE,
            "REPAINT_WAIT_MAX_MS": shown(terminal_repaint_wait::REPAINT_WAIT_MAX_MS),
            "REPAINT_WAIT_MIN_MS": shown(terminal_repaint_wait::REPAINT_WAIT_MIN_MS),
            "REPAINT_WAIT_QUIET_MS": shown(terminal_repaint_wait::REPAINT_WAIT_QUIET_MS),
            "REPAINT_WAIT_UNSENT_MS": shown(terminal_repaint_wait::REPAINT_WAIT_UNSENT_MS),
            "TERMINAL_FIND_HIGHLIGHT_LIMIT": TERMINAL_FIND_HIGHLIGHT_LIMIT,
            "TERMINAL_FONT_SIZE_MAX": shown(TERMINAL_FONT_SIZE_MAX),
            "TERMINAL_FONT_SIZE_MIN": shown(TERMINAL_FONT_SIZE_MIN),
            "TERMINAL_LINE_HEIGHT_DEFAULT": shown(TERMINAL_LINE_HEIGHT_DEFAULT),
            // The original's three waits for a pause in typing, which are one of 500 ms here,
            // because a terminal is built in 10 ms and xterm took 21 to 42.
            "TYPING_HOLD_CAP_MS": 3000,
            "TYPING_HOLD_HARD_CAP_MS": 6000,
            "TYPING_QUIET_MS": shown(terminal_init_queue::TYPING_HOLD_CAP_MS),
            "WEBGL_ATTACH_BUDGET": shown(budget),
        }));
    }
    for case in cases("webgl-retry-delays") {
        case.assert_returns(&DEFAULT_RETRY_DELAYS_MS.map(shown));
    }
}

struct FakeCanvas {
    family: Option<String>,
    can_draw: bool,
}

impl TextMeasurer for FakeCanvas {
    fn body_font_family(&self) -> Option<String> {
        self.family.clone()
    }

    fn text_width(&self, text: &str, _font: &str) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "a short text")]
        let characters = text.chars().count() as f64;
        self.can_draw.then_some(characters * 6.5)
    }
}

#[test]
fn measures_text() {
    for case in cases("mono-font-family") {
        case.assert_returns(&mono_font_family(&case.argument::<String>(0)));
    }
    for case in cases("text-measure") {
        let canvas = FakeCanvas {
            family: case.argument(0),
            can_draw: case.argument(1),
        };
        let text: String = case.argument(2);
        let width = measure_text_width(&canvas, &text, "600 11px sans-serif", case.argument(3));
        case.assert_returns(&json!([body_font_family(&canvas), shown(width)]));
    }
}

fn probe(is_dev: bool) -> (Rc<ScrollLatencyProbe>, Rc<FakeTimers>) {
    let clock = FakeTimers::new();
    let probe = ScrollLatencyProbe::new(
        is_dev,
        Rc::clone(&clock) as Rc<dyn Timers>,
        Rc::clone(&clock) as Rc<dyn Frames>,
    );
    (probe, clock)
}

#[test]
fn times_nothing_in_a_packaged_app() {
    for case in cases("scroll-probe-off") {
        let (probe, _clock) = probe(false);
        let armed = probe.arm(1000.0);
        probe.note_stage("session-1", NotedStage::Send, Some(1), None);
        probe.note_parsed("session-1", 5);
        let reading = probe.read(0.0);
        case.assert_returns(&json!({
            "armed": { "armedAt": shown(armed.armed_at), "armedUntil": shown(armed.armed_until) },
            "armedAt": reading.armed_at,
            "armedUntil": shown(reading.armed_until),
            "events": reading.events,
            "droppedEvents": reading.dropped_events,
        }));
    }
}

/// The original records only in a development build, which the recorder cannot make. The expected values here
/// were read from `src/renderer/utils/scroll-latency-probe.ts`.
#[test]
fn times_a_key_through_a_development_build() {
    let (probe, clock) = probe(true);
    let modifiers = ClickModifiers::default();
    probe.wheel(Some("early"));
    assert_eq!(
        shown(probe.arm(3.0).armed_until),
        1100,
        "never under 100 ms"
    );
    assert_eq!(
        shown(probe.arm(1e9).armed_until),
        121_000,
        "never over two minutes"
    );
    let armed = probe.arm(500.4);
    assert_eq!([armed.armed_at, armed.armed_until].map(shown), [1000, 1500]);
    probe.wheel(Some("a"));
    probe.wheel(None);
    probe.key(Some("a"), "x", &modifiers, 990.5);
    probe.key(Some("a"), "Backspace", &modifiers, 991.0);
    probe.key(Some("a"), "Enter", &modifiers, 992.0);
    let with_control = ClickModifiers {
        ctrl_key: true,
        ..modifiers
    };
    probe.key(Some("a"), "x", &with_control, 993.0);
    clock.advance(499.0);
    probe.note_stage("a", NotedStage::Send, Some(1), Some(RoundTripInput::Key));
    probe.note_parsed("a", 7);
    clock.advance(1.0);
    probe.wheel(Some("late"));
    clock.draw_frame();
    let reading = serde_json::to_value(probe.read(5.0)).unwrap();
    assert_eq!(
        reading["events"],
        json!([
            { "at": 1000.0, "sessionId": "a", "stage": "wheel" },
            { "at": 990.5, "sessionId": "a", "stage": "key" },
            { "at": 991.0, "sessionId": "a", "stage": "key" },
            { "at": 1499.0, "sessionId": "a", "stage": "send", "chars": 1, "input": "key" },
            { "at": 1499.0, "sessionId": "a", "stage": "parsed", "chars": 7 },
            { "at": 1500.0, "sessionId": "a", "stage": "painted" },
        ])
    );
    assert_eq!(reading["droppedEvents"], 0);
    probe.arm(100.0);
    (0..50_002).for_each(|_| probe.wheel(Some("a")));
    let reading = probe.read(5.0);
    assert_eq!((reading.events.len(), reading.dropped_events), (50_000, 2));
}

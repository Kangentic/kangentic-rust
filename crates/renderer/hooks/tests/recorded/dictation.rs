//! Push-to-talk, and the place of its chip. `fixtures/components/dictation.ts` says what each step does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    Bytes, DictationAudioChunk, DictationHoldTrace, DictationMicPermission, DictationModelProgress,
    DictationStartOptions, DictationStartOutcome, GuestMouseButtonEvent,
};
use kangentic_ui_hooks::dictation::audio_capture::Microphone;
use kangentic_ui_hooks::dictation::use_dictation::{
    Dictation, DictationActions, DictationCore, DictationPage, HearsText, ResolveTarget,
    to_preview_case, use_dictation,
};
use kangentic_ui_hooks::dictation::use_dictation_chip_position::{
    ChipPosition, ChipPositionPage, ChipTarget, use_dictation_chip_position,
};
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_stores::dictation::{
    AnchorRect, DictationState, DictationTargetKind, Element as ShownElement, GuestAnchor,
};
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_utils_board::browser::browser_navigation_registry::BrowserNavigationTargets;
use kangentic_ui_utils_board::dictation::dictation_sink::DictationTerminal;
use kangentic_ui_utils_board::dictation::dictation_target::DictationTarget;
use kangentic_ui_utils_board::page::Page as _;
use kangentic_ui_utils_board::terminal::terminal_anchor_registry::TerminalAnchors;
use kangentic_ui_utils_text::input::page_back_registry::PageBacks;
use serde_json::{Map, Value, json};

use crate::check;
use crate::drawing::draw_twice;
use crate::fake_page::{FakeElement, FakePage};
use crate::keys::{Pane, set_global_config, shortcuts};
use crate::play::{FakeWindow, maybe_text, play, read};

/// The page of the scenes in `fixtures/components/dictation.ts`.
fn page() -> Value {
    const FIELDS: &str = "textarea, input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]):not([type=hidden]):not([type=file])";
    let field = |id: &str, parent: &str, kind: &str| {
        json!({
            "id": id, "tag": "INPUT", "type": kind, "value": "say ", "selection": [4, 4], "parent": parent,
            "matches": [FIELDS],
        })
    };
    let guest = |id: &str, answer: Value| json!({ "id": id, "tag": "WEBVIEW", "answer": answer });
    let rect = rect();
    json!({ "active": "body", "nodes": [
        { "id": "body", "tag": "BODY" },
        { "id": "form", "tag": "FORM", "parent": "body", "matches": ["form"] },
        { "id": "two", "tag": "FORM", "parent": "body", "matches": ["form"] },
        field("field", "form", "text"),
        field("first", "two", "text"),
        field("second", "two", "text"),
        field("password", "form", "password"),
        { "id": "editor", "tag": "DIV", "editable": true, "parent": "body" },
        guest("guest", json!({ "eligible": true, "value": "ab", "selectionStart": 1, "selectionEnd": 2, "rect": rect, "richText": false })),
        guest("rich", json!({ "eligible": true, "value": "", "selectionStart": 0, "selectionEnd": 0, "rect": rect, "richText": true })),
        guest("secret", json!({ "eligible": false, "reason": "password", "rect": rect })),
        guest("button", json!({ "eligible": false, "reason": "not-text", "rect": rect })),
        guest("empty", json!({ "eligible": false, "reason": "none" })),
        { "id": "silent", "tag": "WEBVIEW" },
    ] })
}

fn rect() -> Value {
    json!({ "left": 10, "top": 20, "width": 100, "height": 30 })
}

fn id_of(element: Option<&ShownElement>) -> Option<String> {
    Some(element?.get::<FakeElement>().unwrap().id())
}

/// The parts of the state that say something.
fn shown(state: &DictationState) -> Value {
    let guest = state.guest_anchor.as_ref();
    let parts = json!({
        "status": state.status,
        "dictationSessionId": state.dictation_session_id,
        "targetSessionId": state.target_session_id,
        "targetKind": state.target_kind,
        "targetElement": id_of(state.target_element.as_ref()),
        "contentEditableElement": id_of(state.content_editable_element.as_ref()),
        "guestAnchor": guest.map(|guest| json!([id_of(Some(&guest.webview)), guest.rect])),
        "willSubmit": state.will_submit,
        "refusal": state.refusal,
        "partialText": state.partial_text,
        "finalText": state.final_text,
        "error": state.error,
        "busyReason": state.busy_reason,
        "modelProgress": state.model_progress.as_deref(),
        "concealed": state.concealed,
    });
    let said = |(_, value): &(&String, &Value)| {
        !value.is_null() && **value != json!(false) && **value != ""
    };
    let parts = parts.as_object().unwrap().iter().filter(said);
    parts
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Map<_, _>>()
        .into()
}

/// A script for a guest's page is long, so only what it was called with is written down.
fn short(entry: &Value) -> Value {
    if entry[0] != "script" {
        return entry.clone();
    }
    let called = entry[2].as_str().unwrap().rsplit(")(").next();
    json!([entry[0], entry[1], called])
}

struct Main(Rc<FakeWindow>);

impl Main {
    /// Sends what nobody waits for.
    fn tell(&self, name: &str, arguments: &[Value]) {
        drop(self.0.call::<Value>(name, arguments));
    }
    fn call_quietly(&self, name: &str, arguments: &[Value]) -> Answer<()> {
        let answer = self.0.call::<Value>(name, arguments);
        Box::pin(async move { answer.await.map(drop) })
    }
    fn hear_text(&self, name: &str, run: HearsText) -> Subscription {
        let hears = move |said: &Value| run(said[0].as_str().unwrap(), said[1].as_str().unwrap());
        self.0.follow(name, Rc::new(hears))
    }
}

impl DictationTerminal for Main {
    fn live_write(&self, session_id: &str, text: &str) {
        self.tell("dictation.liveWrite", &[json!(session_id), json!(text)]);
    }
    fn submit(
        &self,
        session_id: &str,
        text: &str,
        erase_count: usize,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>> {
        let arguments = [json!(session_id), json!(text), json!(erase_count)];
        self.call_quietly("dictation.submit", &arguments)
    }
}

impl DictationCore for Main {
    fn request_mic(&self) -> Answer<DictationMicPermission> {
        self.0.call("dictation.requestMic", &[])
    }
    fn start(&self, options: &DictationStartOptions) -> Answer<DictationStartOutcome> {
        self.0.call("dictation.start", &[json!(options)])
    }
    fn cancel(&self, dictation_session_id: &str) -> Answer<()> {
        self.call_quietly("dictation.cancel", &[json!(dictation_session_id)])
    }
    fn stop(&self, dictation_session_id: &str, frames_sent: u32) -> Answer<String> {
        let arguments = [json!(dictation_session_id), json!(frames_sent)];
        self.0.call("dictation.stop", &arguments)
    }
    fn commit(&self, session_id: &str, text: &str) -> Answer<()> {
        self.call_quietly("dictation.commit", &[json!(session_id), json!(text)])
    }
    fn send_audio_chunk(&self, chunk: DictationAudioChunk) {
        let mut line = json!(chunk);
        line["pcm"] = json!(chunk.pcm.0);
        self.tell("dictation.sendAudioChunk", &[line]);
    }
    fn hold_trace(&self, trace: DictationHoldTrace) {
        self.tell("dictation.holdTrace", &[json!(trace)]);
    }
    fn prewarm(&self, options: Option<&DictationStartOptions>) {
        self.tell("dictation.prewarm", &[json!(options)]);
    }
    fn on_partial(&self, run: HearsText) -> Subscription {
        self.hear_text("dictation.onPartial", run)
    }
    fn on_final(&self, run: HearsText) -> Subscription {
        self.hear_text("dictation.onFinal", run)
    }
    fn on_model_progress(&self, run: Rc<dyn Fn(&DictationModelProgress)>) -> Subscription {
        let hears = move |progress: &Value| run(&read(progress));
        self.0.follow("dictation.onModelProgress", Rc::new(hears))
    }
    fn on_window_blur(&self, run: Rc<dyn Fn()>) -> Subscription {
        self.0
            .follow("dictation.onWindowBlur", Rc::new(move |_| run()))
    }
    fn on_guest_mouse_button(&self, run: Rc<dyn Fn(&GuestMouseButtonEvent)>) -> Subscription {
        let hears = move |event: &Value| run(&read(event));
        self.0.follow("browser.onGuestMouseButton", Rc::new(hears))
    }
}

type OnFrame = Rc<dyn Fn(Bytes)>;

/// The microphone of a scene. It hears what a step says.
struct FakeMicrophone {
    window: Rc<FakeWindow>,
    open: Rc<RefCell<Option<OnFrame>>>,
}

impl Microphone for FakeMicrophone {
    fn start(&self, on_frame: Box<dyn Fn(Bytes)>) -> Answer<Subscription> {
        let opened = self.window.call::<Value>("mic.open", &[]);
        let (window, open) = (Rc::clone(&self.window), Rc::clone(&self.open));
        Box::pin(async move {
            opened.await?;
            open.replace(Some(on_frame.into()));
            Ok(Subscription::new(move || {
                open.take();
                window.note(json!(["microphone off"]));
            }))
        })
    }
}

/// What `resolve_dictation_target` of `ui-utils-board` finds in the page of the scenes.
fn target_in(page: &FakePage, terminal: Option<String>) -> Option<DictationTarget<FakeElement>> {
    let element = page.active_element().unwrap();
    match element.id().as_str() {
        "body" => Some(DictationTarget::Terminal {
            session_id: terminal?,
        }),
        "password" => Some(DictationTarget::RefusedPassword),
        "editor" => Some(DictationTarget::ContentEditable { element }),
        "field" | "first" | "second" => Some(DictationTarget::Input { element }),
        _ => Some(DictationTarget::Guest { webview: element }),
    }
}

#[test]
fn push_to_talk() {
    check("components/dictation", |case| {
        let window = Rc::new(FakeWindow::default());
        let page = FakePage::new(page());
        let shortcuts = shortcuts(&window);
        let config = shortcuts.config.clone();
        let rebind = Rc::clone(&shortcuts.rebind);
        let dictation: Store<DictationState> = Store::default();
        let (panes, pages) = (
            Rc::<BrowserNavigationTargets>::default(),
            Rc::<PageBacks>::default(),
        );
        let terminal = Rc::new(RefCell::new(Some("a".to_owned())));
        let (looks_at, types_in) = (page.clone(), Rc::clone(&terminal));
        let resolve_target: ResolveTarget<FakeElement> =
            Rc::new(move || target_in(&looks_at, types_in.borrow().clone()));
        let heard = Rc::<RefCell<Option<OnFrame>>>::default();
        let microphone = FakeMicrophone {
            window: Rc::clone(&window),
            open: Rc::clone(&heard),
        };
        let actions = DictationActions::<FakePage>::default();
        let mut parts = DictationPage {
            page: page.clone(),
            core: Rc::new(Main(Rc::clone(&window))),
            microphone: Rc::new(microphone),
            timers: Rc::clone(&window) as _,
            spawner: Rc::clone(&window) as _,
            shortcuts,
            dictation: dictation.clone(),
            resolve_target,
            panes: Rc::clone(&panes),
            pages: Rc::clone(&pages),
            actions: actions.clone(),
            is_pop_out_window: false,
        };
        let steps: Vec<Vec<Value>> = case.argument(0);
        parts.is_pop_out_window = steps[0][0] == "popped out";

        let last = RefCell::new(shown(&dictation.get()));
        let notes = Rc::clone(&window);
        let of_state = dictation.subscribe(move |state, _| {
            let now = shown(state);
            if last.replace(now.clone()) != now {
                notes.note(json!(["state", now]));
            }
        });
        let mounted: Rc<RefCell<Option<Dictation<FakePage>>>> = Rc::default();
        let draws = Rc::clone(&mounted);
        let redraw = window.redraws(move || {
            let drawn = draws.borrow().clone();
            if let Some(drawn) = drawn {
                drawn.after_draw();
            }
        });
        let of_config = config.subscribe(move |_, _| redraw());
        let held: RefCell<Vec<Box<dyn std::any::Any>>> = RefCell::default();
        let answers = play(&window, &steps, |name, values| {
            let text = |at: usize| values[at].as_str().unwrap();
            let element = |at: usize| page.find(Some(text(at))).unwrap();
            match name {
                "settings" => {
                    let mut own = json!({ "dictation": values[0], "hotkeyOverrides": {} });
                    if let Some(combo) = values.get(1) {
                        own["hotkeyOverrides"]["dictation.pushToTalk"] = combo.clone();
                    }
                    set_global_config(&config, &own);
                }
                "loaded" => drop(config.set(|state| state.config_loaded = true)),
                "popped out" => {}
                "mount" => {
                    let made = Dictation::new(parts.clone());
                    made.after_draw();
                    mounted.replace(Some(made));
                    window.note_listeners();
                }
                "unmount" => {
                    let ended = mounted.take();
                    ended.unwrap().end();
                    window.note_listeners();
                }
                "listeners" => window.note_listeners(),
                "focus" => page.set_active(Some(text(0))),
                "leave" => page.disconnect(text(0)),
                "terminal" => drop(terminal.replace(maybe_text(&values[0]))),
                "send" => window.send(text(0), &values[1]),
                "partial" => window.push("dictation.onPartial", &json!(values)),
                "final" => window.push("dictation.onFinal", &json!(values)),
                "progress" => {
                    let progress = json!({ "modelId": "m", "status": values[0], "downloadedBytes": 5, "totalBytes": 10 });
                    window.push("dictation.onModelProgress", &progress);
                }
                "blur" => window.push("dictation.onWindowBlur", &Value::Null),
                "guest" => window.push("browser.onGuestMouseButton", &values[0]),
                "sound" => {
                    let hears = heard.borrow().clone();
                    if let Some(hears) = hears {
                        hears(Bytes(values.iter().map(read).collect()));
                    }
                }
                "act" => match text(0) {
                    "commit" => actions.commit(),
                    "clear" => actions.clear(),
                    _ => actions.cancel(),
                },
                "move to" => actions.move_to_input(element(0)),
                "detach" => window.note(json!(["detached", actions.detach_input(&element(0))])),
                "rebinding" => rebind.set_active(values[0] == true),
                "pane" => {
                    let says = json!({ "id": values[1], "active": values[2], "back": true, "forward": true });
                    let pane = Pane {
                        window: Rc::clone(&window),
                        name: values[0].clone(),
                        says,
                    };
                    held.borrow_mut()
                        .push(Box::new(panes.register(Rc::new(pane))));
                }
                "page" => {
                    let (notes, name) = (Rc::clone(&window), values[0].clone());
                    let back = pages.register(Rc::new(move || {
                        notes.note(json!(["page back", name]));
                        true
                    }));
                    held.borrow_mut().push(Box::new(back));
                }
                "look" => {
                    let entries = page.take_log();
                    if !entries.is_empty() {
                        let entries = entries.iter().map(short);
                        window.note(std::iter::once(json!("page")).chain(entries).collect());
                    }
                }
                other => panic!("no step {other}"),
            }
        });
        drop((of_state, of_config));
        let left = mounted.take();
        if let Some(left) = left {
            left.end();
        }
        answers
    });
}

#[test]
fn the_place_of_the_chip() {
    check("components/dictation-chip", |case| {
        let window = Rc::new(FakeWindow::default());
        let node = |id: &str, parent: &str, place: [i32; 4]| json!({ "id": id, "tag": "DIV", "parent": parent, "rect": place });
        let mut nodes = [
            json!({ "id": "body", "tag": "BODY", "rect": [0, 0, 1000, 800] }),
            node("chip", "body", [0, 0, 120, 30]),
            node("flat", "body", [0, 0, 0, 0]),
            node("wide", "body", [0, 0, 120, 0]),
            node("pane", "body", [100, 100, 400, 300]),
            node("field", "pane", [150, 200, 200, 40]),
            node("low", "pane", [150, 340, 200, 40]),
            node("free", "body", [20, 740, 60, 40]),
            node("terminal", "body", [500, 300, 400, 400]),
            node("guest", "body", [100, 100, 600, 500]),
        ];
        nodes[4]["attributes"] = json!({ "data-anchor-bounds": "" });
        nodes[9]["zoom"] = json!(2);
        let page = FakePage::new(
            json!({ "nodes": nodes.clone(), "active": "body", "viewport": [1000, 800] }),
        );
        let dictation: Store<DictationState> = Store::default();
        let terminals = TerminalAnchors::<FakeElement>::default();
        let chip = Rc::new(RefCell::new(None::<FakeElement>));
        let mounted: Rc<RefCell<Option<ChipPosition<FakePage>>>> = Rc::default();
        let (draws, drawn_chip, of) = (Rc::clone(&mounted), Rc::clone(&chip), dictation.clone());
        let draw: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(position) = &*draws.borrow() {
                position.after_draw(drawn_chip.borrow().clone(), ChipTarget::read(&of.get()));
            }
        });
        let draws = Rc::clone(&draw);
        let redraw = window.redraws(move || draws());
        let of_state = dictation.subscribe(move |_, _| redraw());
        let shown = Rc::new(RefCell::new(Value::Null));
        let before = RefCell::new(Value::Null);
        let changes = Rc::new(Cell::new(0));
        let held: RefCell<Vec<Box<dyn std::any::Any>>> = RefCell::default();
        let find = |id: &Value| page.find(id.as_str());
        let steps: Vec<Vec<Value>> = case.argument(0);
        let answers = play(&window, &steps, |name, values| match name {
            "chip" => {
                chip.replace(find(&values[0]));
                draw();
            }
            "mount" => {
                let position = ChipPosition::new(ChipPositionPage {
                    page: page.clone(),
                    terminals: terminals.clone(),
                    frames: Rc::clone(&window) as _,
                    dictation: dictation.clone(),
                });
                let (shows, counts) = (Rc::clone(&shown), Rc::clone(&changes));
                let following = position.placement().subscribe(move |placement, _| {
                    counts.set(counts.get() + 1);
                    shows.replace(json!(placement.0));
                });
                held.borrow_mut().push(Box::new(following));
                mounted.replace(Some(position));
                draw();
            }
            "unmount" => drop(mounted.take()),
            "target" => {
                let fields = &values[0];
                let element = |name: &str| find(&fields[name]).map(ShownElement::new);
                let guest = element("guest").map(|webview| {
                    Shared::new(GuestAnchor {
                        webview,
                        rect: read::<AnchorRect>(&rect()),
                    })
                });
                dictation.set(|state| {
                    state.target_kind = read::<Option<DictationTargetKind>>(&fields["targetKind"]);
                    state.target_session_id = maybe_text(&fields["targetSessionId"]);
                    state.target_element = element("targetElement");
                    state.content_editable_element = element("contentEditableElement");
                    state.guest_anchor = guest;
                });
            }
            "status" => drop(dictation.set(|state| state.partial_text = "one".to_owned())),
            "terminal" => {
                let registered = terminals.register(values[0].as_str(), find(&values[1]));
                held.borrow_mut().push(Box::new(registered));
            }
            "size" => {
                let mut moved = nodes
                    .iter()
                    .find(|node| node["id"] == values[0])
                    .unwrap()
                    .clone();
                moved["rect"] = values[1].clone();
                page.change(values[0].as_str().unwrap(), |node| *node = read(&moved));
            }
            "leave" => page.disconnect(values[0].as_str().unwrap()),
            "look" => {
                let now = shown.borrow().clone();
                if before.replace(now.clone()) != now {
                    window.note(json!(["chip", now]));
                    assert_eq!(changes.take(), 1, "it tells of each change once");
                }
                assert_eq!(changes.take(), 0, "it tells of nothing that stayed");
            }
            other => panic!("no step {other}"),
        });
        drop(of_state);
        answers
    });
}

/// The page gives an element one drawing after it asked for it. The original has it at once.
#[test]
fn the_chip_is_placed_as_soon_as_it_is_there() {
    let window = Rc::new(FakeWindow::default());
    let page = FakePage::new(json!({ "nodes": [
        { "id": "chip", "tag": "DIV", "rect": [0, 0, 120, 30] },
        { "id": "field", "tag": "INPUT", "rect": [150, 200, 200, 40] },
    ] }));
    let position = ChipPosition::new(ChipPositionPage {
        page: page.clone(),
        terminals: TerminalAnchors::default(),
        frames: Rc::clone(&window) as _,
        dictation: Store::default(),
    });
    let field = DictationState {
        target_kind: Some(DictationTargetKind::Input),
        target_element: page.find(Some("field")).map(ShownElement::new),
        ..DictationState::default()
    };
    let place = || json!(position.placement().get().0);
    position.after_draw(None, ChipTarget::read(&field));
    assert_eq!(place(), Value::Null);
    position.after_draw(page.find(Some("chip")), ChipTarget::read(&field));
    assert_eq!(
        place(),
        json!({ "left": 190.0, "top": 256.0, "placement": "below" })
    );
}

#[test]
fn a_text_all_in_capitals() {
    check("components/preview-case", |case| {
        to_preview_case(&case.argument::<String>(0))
    });
}

/// The browser's audio thread loads this script, so it is the original's.
#[test]
fn the_script_of_the_microphone_is_the_originals() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    let original =
        std::fs::read_to_string(format!("{root}/src/renderer/audio/pcm-worklet.js")).unwrap();
    let own = include_str!("../../src/dictation/pcm-worklet.js");
    let lines = |script: &str| script.lines().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(lines(own), lines(&original));
}

#[test]
fn the_hooks_of_dictation_are_drawn() {
    let window = Rc::new(FakeWindow::default());
    let parts = DictationPage {
        page: FakePage::new(page()),
        core: Rc::new(Main(Rc::clone(&window))),
        microphone: Rc::new(FakeMicrophone {
            window: Rc::clone(&window),
            open: Rc::default(),
        }),
        timers: Rc::clone(&window) as _,
        spawner: Rc::clone(&window) as _,
        shortcuts: shortcuts(&window),
        dictation: Store::default(),
        resolve_target: Rc::new(|| None),
        panes: Rc::default(),
        pages: Rc::default(),
        actions: DictationActions::<FakePage>::default(),
        is_pop_out_window: false,
    };
    draw_twice(
        |dom| dom.with_root_context(parts),
        use_dictation::<FakePage>,
    );
    window.take_lines();
    window.note_listeners();
    assert_eq!(window.take_lines(), [json!(["listeners", []])]);

    let chip = ChipPositionPage {
        page: FakePage::new(page()),
        terminals: TerminalAnchors::<FakeElement>::default(),
        frames: Rc::clone(&window) as _,
        dictation: Store::default(),
    };
    draw_twice(
        |dom| dom.with_root_context(chip),
        || assert!(use_dictation_chip_position::<FakePage>(None).is_none()),
    );
}

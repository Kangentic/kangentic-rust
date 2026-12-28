//! The hooks of the pane, played beside the originals. `fixtures/record/plays.ts` has the steps.

use crate::support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use kangentic_port_fixtures::load;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::keybindings::combo_match::{ComboKeyState, key_state_matches_combo};
use kangentic_shared_content::keybindings::registry::get_keybinding;
use kangentic_shared_types::{BrowserPaneVisibility, BrowserPickedElement, Number};
use kangentic_ui_browser::annotations::annotation_bar::AnnotationBarCorner;
use kangentic_ui_browser::annotations::annotation_layer_script::{
    AnnotationLayerRect, AnnotationLayerStatus,
};
use kangentic_ui_browser::annotations::use_browser_annotations::{
    AnnotationRowView, Annotations, AnnotationsInput, Marks, use_browser_annotations, viewport_of,
};
use kangentic_ui_browser::browser_pane::use_shortcuts;
use kangentic_ui_browser::capture_composite::composite_capture;
use kangentic_ui_browser::close_browser::{
    close_browser_for_dead_guest, close_browser_for_task, forget_url_of_closed_page,
};
use kangentic_ui_browser::guest_capture::{capture_guest_frame_with_retry, within_timeout};
use kangentic_ui_browser::pane::{Pane, PaneElements, PaneError, PaneIdentity, PaneStart};
use kangentic_ui_browser::use_browser_url::{BrowserUrls, PaneOwner, use_browser_url};
use kangentic_ui_browser::use_drawing_overlay::{
    DrawPoint, DrawingCanvas, DrawingHost, DrawingOverlay, Pointer, Stroke, chorded_stroke_change,
};
use kangentic_ui_browser::webview_types::SCRIPT_TIMEOUT;
use kangentic_ui_hooks::input::{Handler, InputEvent, InputKind, InputPage, InputTarget};
use kangentic_ui_hooks::reactive::{Live, use_live};
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_stores_board::{Shared, start};
use kangentic_ui_utils_board::keybindings::ComboEvent;
use serde::Serialize;
use serde_json::{Value, json};
use support::{Scene, app, play, read};

/// Starts work that writes down how it ends.
fn says<T: Serialize>(
    scene: &Rc<Scene>,
    word: &'static str,
    work: impl Future<Output = Result<T, CaughtError>> + 'static,
) {
    let notes = Rc::clone(scene);
    let work = async move {
        match work.await {
            Ok(value) if word == "done" => drop((value, notes.note(json!([word])))),
            Ok(value) => notes.note(json!([word, value])),
            Err(error) => notes.note(json!(["failed", error.message])),
        }
    };
    drop(start(|rest| scene.spawn(rest), work));
}

/// Draws a component, which ends with the step `unmount`.
fn draw(scene: &Rc<Scene>, mut dom: VirtualDom) {
    dom.rebuild_in_place();
    scene.dom.replace(Some(dom));
    scene.settle();
}

fn owner() -> PaneOwner {
    PaneOwner {
        task_id: "task".to_owned(),
        project_id: Some("project".to_owned()),
    }
}

fn change_owner(owner: &mut PaneOwner, change: &Value) {
    if let Some(task_id) = change.get("taskId") {
        owner.task_id = read(task_id);
    }
    if let Some(project_id) = change.get("projectId") {
        owner.project_id = read(project_id);
    }
}

#[derive(Clone)]
struct UrlScene {
    app: kangentic_ui_browser::app::BrowserApp,
    input: Live<Option<(PaneOwner, u64)>>,
    urls: Live<Option<BrowserUrls>>,
}

#[component]
fn Urls() -> Element {
    let scene = use_context::<UrlScene>();
    let (owner, token) = use_live(&scene.input).unwrap();
    let (urls, _) = use_browser_url(&scene.app, &owner, token);
    use_hook(|| scene.urls.set(|shown| shown.0 = Some(urls)));
    rsx! {}
}

/// A [`Live`] starts with a default, which not every value here has.
fn put<T: Clone + PartialEq + 'static>(live: &Live<Option<T>>, value: T) {
    live.set(|live| live.0 = Some(value));
}

#[test]
fn the_addresses_of_a_pane() {
    play("url-plays", |scene| {
        let shown = UrlScene {
            app: app(scene),
            input: Live::default(),
            urls: Live::default(),
        };
        put(&shown.input, (owner(), 0));
        draw(
            scene,
            VirtualDom::new(Urls).with_root_context(shown.clone()),
        );
        let scene = Rc::clone(scene);
        move |name, values| {
            let urls = shown.urls.get().0.clone().unwrap();
            let text = || read::<String>(&values[0]);
            match name {
                "draw" => {
                    let (mut owner, mut token) = shown.input.get().0.clone().unwrap();
                    change_owner(&mut owner, &values[0]);
                    token = values[0].get("refreshToken").map_or(token, read);
                    put(&shown.input, (owner, token));
                }
                "unmount" => drop(scene.dom.take()),
                "for-task" => says(&scene, "done", urls.save_for_task(text())),
                "for-project" => says(&scene, "done", urls.save_for_project(text())),
                "clear-task" => says(&scene, "done", urls.clear_task_override()),
                "record" => urls.record_navigation(&text()),
                "show" => {
                    let state = urls.state().get().0.clone();
                    let resolved = state.resolved();
                    scene.note(json!(["shows", {
                        "loading": state.loading, "effectiveUrl": resolved.effective_url,
                        "source": resolved.source, "projectDefault": state.project_default,
                        "taskOverride": state.task_override,
                    }]));
                }
                other => panic!("no step {other}"),
            }
        }
    });
}

#[derive(Clone)]
struct AnnotationScene {
    annotations: Annotations,
    input: Live<Option<AnnotationsInput>>,
}

#[component]
fn AnnotationsHost() -> Element {
    let scene = use_context::<AnnotationScene>();
    let input = use_live(&scene.input).unwrap();
    use_browser_annotations(&scene.annotations, &input);
    rsx! {}
}

fn row(row: &AnnotationRowView) -> Value {
    json!({
        "id": row.id, "number": row.number, "note": row.note, "active": row.active,
        "onPage": row.on_page, "url": row.url, "items": row.items,
    })
}

fn picked(selector: &Value) -> BrowserPickedElement {
    read(&json!({
        "selector": selector, "tagName": "BUTTON", "classes": [], "role": "button", "accessibleName": selector,
        "rect": { "x": 0, "y": 0, "width": 10, "height": 10 }, "computedStyles": {}, "outerHTML": "",
        "ancestors": [],
    }))
}

/// Draws the marks again and writes down what the page answers.
fn refresh(scene: &Rc<Scene>, annotations: &Annotations, marks: &Marks) {
    let status = annotations.refresh_status(marks);
    let notes = Rc::clone(scene);
    let refreshes = async move { notes.note(json!(["refreshed", status.await])) };
    drop(start(|rest| scene.spawn(rest), refreshes));
}

/// The original waits for ever, so no recording has this.
#[test]
fn a_host_that_gives_up_a_wait_is_asked_again() {
    let scene = Rc::new(Scene::default());
    let annotations = Annotations::new(app(&scene), scene.clone(), owner(), || None);
    let shown = AnnotationScene {
        annotations: annotations.clone(),
        input: Live::default(),
    };
    put(
        &shown.input,
        AnnotationsInput {
            owner: owner(),
            current_url: "http://localhost:5173/settings".to_owned(),
            zoom_factor: 1.0,
            hidden: false,
        },
    );
    draw(
        &scene,
        VirtualDom::new(AnnotationsHost).with_root_context(shown),
    );
    annotations.add_element(picked(&json!("#a")), "");
    scene.settle();
    drop(scene.heard());

    let gives_up = CaughtError {
        name: Some(SCRIPT_TIMEOUT.to_owned()),
        ..CaughtError::default()
    };
    scene.fail("guest.nextBadgeClick", gives_up);
    let asks_again = [
        json!(["call", "guest.cancelBadgeWait"]),
        json!(["call", "guest.nextBadgeClick"]),
    ];
    assert_eq!(scene.heard(), asks_again);
    // Any other failure means that the page is gone.
    scene.fail("guest.nextBadgeClick", CaughtError::default());
    assert_eq!(scene.heard(), Vec::<Value>::new());
    scene.end();
}

fn pane(scene: &Rc<Scene>) -> Pane {
    let app = app(scene);
    let identity = PaneIdentity {
        session_id: "session".to_owned(),
        task_id: "task".to_owned(),
        cwd: "/project".to_owned(),
        project_id: Some("project".to_owned()),
        visibility: BrowserPaneVisibility::Showing,
    };
    let start = PaneStart {
        urls: BrowserUrls::new(app.clone(), identity.owner()),
        identity,
        elements: PaneElements::default(),
        first_url: "http://localhost:5173/settings".to_owned(),
        bar_corner: AnnotationBarCorner::default(),
    };
    Pane::new(app, scene.clone(), start)
}

/// The original sends only from a page with a canvas, so no recording has this.
#[test]
fn a_send_that_fails_keeps_every_mark() {
    let scene = Rc::new(Scene::default());
    let pane = pane(&scene);
    let marks = || json!(pane.annotations().send_inputs(None));
    let sends = || {
        pane.send_drawn(Vec::new(), (800.0, 900.0));
        scene.settle();
        scene.answer("guest.capturePage", json!("data:image/png;base64,PAGE"));
        scene.answer("guest.render", Value::Null);
    };
    let annotations = pane.annotations();
    annotations.add_element(picked(&json!("#save")), "Make this wider");
    let made = marks();
    assert_eq!(made[0]["note"], "Make this wider");

    sends();
    assert!(pane.state().get().0.sending);
    let gone = CaughtError {
        message: "The agent is not running".to_owned(),
        ..CaughtError::default()
    };
    scene.fail("browser.captureAndSend", gone);
    let state = pane.state().get().0.clone();
    let told = PaneError::Said("The agent is not running".to_owned());
    assert_eq!((state.sending, state.error), (false, Some(told)));
    assert_eq!(marks(), made);

    // The next one lands, and takes them.
    sends();
    scene.answer("browser.captureAndSend", json!({ "filePath": "page.png" }));
    assert_eq!(marks(), json!([]));
    scene.end();
}

/// The keys of the whole app's page.
#[derive(Default)]
struct Keys {
    last_id: Cell<u32>,
    listeners: Rc<RefCell<Vec<(u32, Handler)>>>,
}

struct Pressed {
    key: ComboKeyState,
    is_taken: Cell<bool>,
}

impl InputEvent for Pressed {
    fn input(&self) -> ComboEvent<'_> {
        ComboEvent::Key(&self.key)
    }
    fn is_repeat(&self) -> bool {
        false
    }
    fn time_stamp(&self) -> f64 {
        0.0
    }
    fn prevent_default(&self) {
        self.is_taken.set(true);
    }
    fn stop_propagation(&self) {}
    /// It goes to no element of the pane.
    fn page_event(&self) -> Option<&web_sys::Event> {
        None
    }
}

impl InputPage for Keys {
    fn listen(
        &self,
        _: InputTarget,
        kind: InputKind,
        _: bool,
        run: Handler,
    ) -> kangentic_ui_stores::Subscription {
        assert_eq!(kind, InputKind::KeyDown);
        let id = self.last_id.get() + 1;
        self.last_id.set(id);
        self.listeners.borrow_mut().push((id, run));
        let listeners = Rc::clone(&self.listeners);
        kangentic_ui_stores::Subscription::new(move || {
            listeners.borrow_mut().retain(|(known, _)| *known != id);
        })
    }
}

fn with_ctrl(key: &str) -> ComboKeyState {
    ComboKeyState {
        key: key.to_owned(),
        ctrl_key: true,
        ..ComboKeyState::default()
    }
}

impl Keys {
    /// Whether the pane took the key, with Ctrl held.
    fn press(&self, key: &str) -> bool {
        let pressed = Pressed {
            key: with_ctrl(key),
            is_taken: Cell::default(),
        };
        let listeners = self.listeners.borrow().clone();
        listeners.iter().for_each(|(_, run)| run(&pressed));
        pressed.is_taken.get()
    }
}

#[derive(Clone)]
struct KeyScene {
    pane: Pane,
    overlay: DrawingOverlay,
    keys: Rc<Keys>,
}

#[component]
fn PaneKeys() -> Element {
    let scene = use_context::<KeyScene>();
    use_context_provider(|| Shortcuts {
        config: kangentic_ui_stores::Store::default(),
        rebind: Rc::default(),
        page: scene.keys.clone(),
        is_mac: false,
    });
    let state = use_live(scene.pane.state());
    let annotations = use_live(scene.pane.annotations().state());
    use_shortcuts(&scene.pane, &scene.overlay, &state, &annotations);
    rsx! {}
}

#[test]
fn the_send_key_works_only_in_a_note() {
    let scene = Rc::new(Scene::default());
    let pane = pane(&scene);
    pane.annotations()
        .add_element(picked(&json!("#save")), "Make this wider");
    // The mouse is over the pane, which is enough for its other keys.
    pane.hover(true);
    let shown = KeyScene {
        overlay: DrawingOverlay::new(app(&scene), scene.clone(), scene.clone()),
        keys: Rc::default(),
        pane: pane.clone(),
    };
    let keys = Rc::clone(&shown.keys);
    draw(&scene, VirtualDom::new(PaneKeys).with_root_context(shown));

    let send = get_keybinding("browser.sendAnnotations").unwrap();
    let is_it = key_state_matches_combo(&with_ctrl("Enter"), send.default_combo, false);
    assert!(is_it, "{} is another key", send.default_combo);
    assert!(!keys.press("Enter"));
    assert!(keys.press("z"));
    // The mark is gone, and nothing was sent: the note is still there.
    let left = json!(pane.annotations().send_inputs(None));
    assert_eq!(left[0]["note"], "Make this wider");
    assert_eq!(left[0]["items"], json!([]));
    scene.end();
}

#[test]
fn the_annotations_of_a_pane() {
    play("annotation-plays", |scene| {
        let app = app(scene);
        let bar: Live<Option<Shared<AnnotationLayerRect>>> = Live::default();
        let bar_now = bar.clone();
        let bar_rect = move || bar_now.get().0.as_ref().map(|rect| **rect);
        let input = AnnotationsInput {
            owner: owner(),
            current_url: "http://localhost:5173/settings".to_owned(),
            zoom_factor: 1.0,
            hidden: false,
        };
        let shown = AnnotationScene {
            annotations: Annotations::new(app, scene.clone(), owner(), bar_rect),
            input: Live::default(),
        };
        put(&shown.input, input);
        let dom = VirtualDom::new(AnnotationsHost).with_root_context(shown.clone());
        draw(scene, dom);
        let scene = Rc::clone(scene);
        let held = std::cell::RefCell::new(shown.annotations.marks());
        move |name, values| {
            let annotations = &shown.annotations;
            let text = |place: usize| read::<String>(&values[place]);
            match name {
                "draw" => {
                    let mut input = shown.input.get().0.clone().unwrap();
                    let change = &values[0];
                    change_owner(&mut input.owner, change);
                    input.current_url = change.get("currentUrl").map_or(input.current_url, read);
                    input.zoom_factor = change.get("zoomFactor").map_or(input.zoom_factor, read);
                    input.hidden = change.get("hidden").map_or(input.hidden, read);
                    put(&shown.input, input);
                }
                "bar" => put(&bar, Shared::new(read(&values[0]))),
                "unmount" => drop(scene.dom.take()),
                "add" => annotations.add_element(picked(&values[0]), &text(1)),
                "stroke" => {
                    let (annotations, notes) = (annotations.clone(), Rc::clone(&scene));
                    let (stroke, note): (Stroke, _) = (read(&values[0]), text(1));
                    let adds = async move {
                        let take_note = || {
                            notes.note(json!(["takes the note"]));
                            note
                        };
                        annotations.add_overlay_stroke(&stroke, take_note).await;
                    };
                    drop(start(|rest| scene.spawn(rest), adds));
                }
                "undo" => annotations.undo(),
                "next" => annotations.next(),
                "select" => annotations.select(&text(0)),
                "note" => annotations.change_note(&text(0), &text(1)),
                "remove" => annotations.remove(&text(0)),
                "remove-item" => annotations.remove_one(&text(0), &text(1)),
                "hover-annotation" => annotations.hover_annotation(read(&values[0])),
                "hover-item" => annotations.hover_item(read(&values[0])),
                "clear" => annotations.clear_all(),
                "clear-sent" => annotations.clear_sent(&read(&values[0])),
                "send" => {
                    let latest: Option<AnnotationLayerStatus> = read(&values[0]);
                    let inputs = annotations.send_inputs(latest.as_ref());
                    scene.note(json!(["sends", inputs, latest.as_ref().map(viewport_of)]));
                }
                "refresh" => refresh(&scene, annotations, &annotations.marks()),
                "hold" => drop(held.replace(annotations.marks())),
                "refresh-held" => refresh(&scene, annotations, &held.borrow()),
                "show" => {
                    let state = annotations.state().get().0.clone();
                    let url = &shown.input.get().0.clone().unwrap().current_url;
                    let rows: Vec<Value> = state.rows(url).iter().map(row).collect();
                    scene.note(json!([
                        "shows",
                        rows,
                        state.session.active_id,
                        annotations.current_ids(),
                        state.has_annotations(),
                        state.sendable_count(),
                    ]));
                }
                other => panic!("no step {other}"),
            }
        }
    });
}

impl DrawingHost for Scene {
    fn on_stroke_start(&self) {
        self.note(json!(["starts"]));
    }

    fn on_stroke_end(&self, stroke: Stroke) -> LocalBoxFuture<'static, ()> {
        let taken = self.call("host.takes", vec![json!(stroke)]);
        taken.map(drop).boxed_local()
    }

    fn on_click(&self, point: DrawPoint) {
        self.note(json!(["clicks", point]));
    }

    fn on_hover(&self, point: Option<DrawPoint>) {
        self.note(json!(["hovers", point]));
    }

    fn on_middle_drag(&self, delta_x: f64, delta_y: f64, point: DrawPoint) {
        self.note(json!(["drags", delta_x, delta_y, point]));
    }
}

impl DrawingCanvas for Scene {
    fn capture(&self, pointer_id: i32) {
        self.note(json!(["captures", pointer_id]));
    }

    fn release(&self, pointer_id: i32) {
        self.note(json!(["releases", pointer_id]));
    }

    fn draw(&self, _: &[Shared<Stroke>]) {}
}

#[test]
fn drawing_over_the_page() {
    play("drawing-plays", |scene| {
        let overlay = DrawingOverlay::new(app(scene), scene.clone(), scene.clone());
        overlay.enable(true);
        let scene = Rc::clone(scene);
        move |name, values| match name {
            "enable" => overlay.enable(read(&values[0])),
            "pointer" => {
                let kind = values[0].as_str().unwrap();
                let pointer = Pointer {
                    id: 7,
                    button: read(&values[1]),
                    buttons: read(&values[2]),
                    // The canvas stands at 10, 20.
                    point: DrawPoint {
                        x: read::<f64>(&values[3]) - 10.0,
                        y: read::<f64>(&values[4]) - 20.0,
                    },
                    is_lift: kind == "pointerup",
                };
                match kind {
                    "pointerdown" => overlay.pointer_down(pointer),
                    "pointermove" => overlay.pointer_move(pointer),
                    "pointerup" | "pointercancel" => overlay.pointer_up(pointer),
                    "pointerleave" => overlay.pointer_leave(pointer),
                    other => panic!("no event {other}"),
                }
            }
            "show" => scene.note(json!(["shows", overlay.strokes()])),
            other => panic!("no step {other}"),
        }
    });
}

#[test]
fn the_left_button_beside_another_one() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "chorded-stroke") {
        let change = chorded_stroke_change(case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&change);
    }
}

#[test]
fn pictures_of_the_page() {
    play("picture-plays", |scene| {
        let app = app(scene);
        let scene = Rc::clone(scene);
        move |name, values| {
            let (page, timers) = (Rc::clone(&scene), Rc::clone(&app.timers));
            match name {
                "capture" => {
                    let attempts = read(&values[0]);
                    says(&scene, "gives", async move {
                        let frame =
                            capture_guest_frame_with_retry(&*page, &timers, attempts).await?;
                        Ok(frame.map(|frame| frame.data_url))
                    });
                }
                "within" => {
                    let limit = read(&values[0]);
                    let work = scene.call("guest.works", Vec::new());
                    says(&scene, "gives", async move {
                        within_timeout(&timers, work, limit).await.transpose()
                    });
                }
                "composite" => {
                    let strokes: Vec<Stroke> = read(&values[0]);
                    let size: (Number, Number) = (read(&values[1]), read(&values[2]));
                    says(&scene, "gives", async move {
                        let size = (size.0.get(), size.1.get());
                        composite_capture(&*page, &timers, &*page, &strokes, size).await
                    });
                }
                other => panic!("no step {other}"),
            }
        }
    });
}

#[test]
fn closing_a_pane() {
    play("closing-plays", |scene| {
        let app = app(scene);
        let scene = Rc::clone(scene);
        move |name, values| {
            let notes = Rc::clone(&scene);
            let text = |place: usize| read::<Option<String>>(&values[place]);
            match name {
                "has" => {
                    let guests: Vec<(String, i64)> = read(&values[2]);
                    app.sessions.set(|state| {
                        state.browser_open_tasks = read(&values[0]);
                        state.browser_held_tasks = read(&values[1]);
                        state.browser_guest_tasks = Shared::new(guests.into_iter().collect());
                        state.browser_offscreen_tasks = read(&values[3]);
                    });
                }
                "close" => {
                    let (task_id, project_id) = (text(0).unwrap(), text(1));
                    let closes = close_browser_for_task(
                        &app.core,
                        &app.window,
                        &app.sessions,
                        task_id,
                        project_id,
                    );
                    scene.spawn(Box::pin(async move {
                        closes.await;
                        notes.note(json!(["closed"]));
                    }));
                }
                "dead" => close_browser_for_dead_guest(&app, &text(0).unwrap()),
                "forget" => {
                    let forgets =
                        forget_url_of_closed_page(&app, &text(0).unwrap(), text(1).as_deref());
                    scene.spawn(Box::pin(async move {
                        forgets.await;
                        notes.note(json!(["forgotten"]));
                    }));
                }
                "show" => {
                    let state = app.sessions.get();
                    scene.note(json!([
                        "shows",
                        state.browser_open_tasks,
                        state.browser_held_tasks
                    ]));
                }
                other => panic!("no step {other}"),
            }
        }
    });
}

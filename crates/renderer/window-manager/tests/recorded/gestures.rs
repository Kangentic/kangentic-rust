//! The drags of a layer, on a page made of elements that write down what a drag does to them.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_port_fixtures::Case;
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use kangentic_ui_window_manager::components::{
    FootprintDrag, FootprintEdge, FootprintPlace, SeamDrag, SeamPlace,
};
use kangentic_ui_window_manager::dnd::gesture_page::{
    GesturePage, LandingPreview, Pane, PaneElement, Pointer,
};
use kangentic_ui_window_manager::dnd::snap_keys::snap_window_by_key;
use kangentic_ui_window_manager::dnd::use_window_drag::{WindowDrag, WindowGesture};
use kangentic_ui_window_manager::dnd::use_window_resize::WindowResize;
use kangentic_ui_window_manager::store::geometry::{ContainerSize, PixelRect};
use kangentic_ui_window_manager::store::window_store::{WindowManagerOptions, WindowStoreState};
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGate;
use kangentic_ui_window_manager::tiling::resolve_layout::{LayoutOptions, resolve_tile_layout};
use kangentic_ui_window_manager::{WindowContentKind, WindowManager};
use serde::Deserialize;
use serde_json::{Value, json};

use super::cases;
use super::gate::{FakeWindow, gate_of, pointer as gate_pointer};
use super::scene::{Step, plain, read};
use super::store::{self, act};

const OVERLAY: PixelRect = PixelRect {
    left: 64.0,
    top: 40.0,
    width: 1200.0,
    height: 800.0,
};
const OVERLAY_SIZE: ContainerSize = ContainerSize {
    width: OVERLAY.width,
    height: OVERLAY.height,
};
const SEAM_PX: f64 = 10.0;

pub type Lines = Rc<RefCell<Vec<Value>>>;

pub fn note(lines: &Lines, line: Value) {
    lines.borrow_mut().push(plain(line));
}

struct FakePane {
    name: String,
    rect: PixelRect,
    held: Cell<Option<i32>>,
    lines: Lines,
}

impl PaneElement for FakePane {
    fn rect(&self) -> PixelRect {
        self.rect
    }

    fn set_style(&self, name: &str, value: &str) {
        note(&self.lines, json!(["style", self.name, name, value]));
    }

    fn hold_pointer(&self, pointer_id: i32) {
        self.held.set(Some(pointer_id));
        note(&self.lines, json!(["hold", self.name, pointer_id]));
    }

    fn release_pointer(&self, pointer_id: i32) {
        if self.held.get() == Some(pointer_id) {
            self.held.set(None);
            note(&self.lines, json!(["let go", self.name, pointer_id]));
        }
    }

    fn change_layout(&self, change: Box<dyn FnOnce()>) {
        note(&self.lines, json!(["layout change", self.name]));
        change();
    }
}

#[derive(Default)]
pub struct FakePage {
    panes: RefCell<HashMap<String, Pane>>,
    /// What is not drawn.
    missing: RefCell<Vec<String>>,
    pub lines: Lines,
}

impl FakePage {
    fn known(&self, name: &str, rect: PixelRect) -> Pane {
        let mut panes = self.panes.borrow_mut();
        let pane = panes.entry(name.to_owned()).or_insert_with(|| {
            Rc::new(FakePane {
                name: name.to_owned(),
                rect,
                held: Cell::new(None),
                lines: Rc::clone(&self.lines),
            })
        });
        Rc::clone(pane)
    }

    fn overlay(&self) -> Option<Pane> {
        Some(self.known("overlay", OVERLAY))
    }
}

impl GesturePage for FakePage {
    fn by_test_id(&self, test_id: &str) -> Option<Pane> {
        let is_missing = self
            .missing
            .borrow()
            .iter()
            .any(|missing| missing == test_id);
        (!is_missing).then(|| self.known(test_id, OVERLAY))
    }

    fn set_text_selectable(&self, is_selectable: bool) {
        note(
            &self.lines,
            json!(["select", if is_selectable { "" } else { "none" }]),
        );
    }
}

impl LandingPreview for FakePage {
    fn show(&self, rect: PixelRect) {
        note(&self.lines, json!(["preview", rect]));
    }

    fn hide(&self) {
        note(&self.lines, json!(["preview", null]));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layer {
    min: ContainerSize,
    #[serde(default)]
    host_arranged: bool,
}

/// A layer, its page, and what is written down of both.
struct Stage {
    manager: WindowManager,
    page: Rc<FakePage>,
    window: Rc<FakeWindow>,
    gate: ManagerResizeGate,
    was_gated: Cell<bool>,
}

impl Stage {
    fn new(actions: Vec<Step>) -> Self {
        let manager = WindowManager::new(WindowManagerOptions {
            id_prefix: "w",
            kind: WindowContentKind::TaskDetail,
            anchor_to_task_id: None,
        });
        for action in actions {
            act(&manager, &store::Step(action));
        }
        let window = Rc::new(FakeWindow::default());
        let trace = Rc::new(TerminalTrace::new(false, Rc::clone(&window) as _));
        Self {
            manager,
            page: Rc::default(),
            gate: gate_of(&window, &trace),
            window,
            was_gated: Cell::new(false),
        }
    }

    fn lines(&self) -> &Lines {
        &self.page.lines
    }

    fn took(&self, is_taken: bool) {
        if is_taken {
            note(self.lines(), json!(["taken"]));
        }
    }

    fn note_gate(&self) {
        let is_gated = self.gate.is_in_progress();
        if self.was_gated.replace(is_gated) != is_gated {
            note(self.lines(), json!(["gate", is_gated]));
        }
    }

    /// Gives the lines written down in each step. `play` does the steps the scene has of its own.
    fn play(&self, steps: &[Step], play: impl Fn(&str, &[Value])) -> Vec<Vec<Value>> {
        let seen = |state: &WindowStoreState| {
            let windows = state.windows.values();
            let windows = windows
                .map(|window| json!({ "id": window.id, "state": window.state, "geometry": window.geometry }));
            json!({
                "windows": windows.collect::<Vec<_>>(),
                "order": &*state.order,
                "tileTree": state.tile_tree,
                "tileTreeRect": state.tile_tree_rect,
            })
        };
        let last = RefCell::new(seen(&self.manager.get()));
        let lines = Rc::clone(self.lines());
        let _hears = self.manager.store().subscribe(move |state, _| {
            let now = seen(state);
            if last.replace(now.clone()) != now {
                note(&lines, json!(["windows", now]));
            }
        });
        let one = |step: &Step| {
            let (name, values) = step.split_first().expect("a step starts with its name");
            match name.as_str().expect("a name") {
                "wait" => self.window.wait(read(values, 0)),
                "gate" => {
                    let name: String = read(values, 0);
                    self.window.send(&name, gate_pointer(&values[1]));
                    self.note_gate();
                }
                name => play(name, values),
            }
            self.window.run_microtasks();
            self.lines().take()
        };
        steps.iter().map(one).collect()
    }
}

/// The pointer of a step, whose place is at `index`.
fn pointer(values: &[Value], index: usize) -> Pointer {
    let more = values.get(index + 2);
    let field = |name: &str, usual: i64| more.and_then(|more| more[name].as_i64()).unwrap_or(usual);
    Pointer {
        id: field("pointerId", 1).try_into().expect("a pointer"),
        button: field("button", 0).try_into().expect("a button"),
        x: read(values, index),
        y: read(values, index + 1),
    }
}

/// The frame of a window, at its place in the overlay.
fn frame_of(stage: &Stage, window_id: &str, rect: PixelRect) -> Option<Pane> {
    let rect = PixelRect {
        left: rect.left + OVERLAY.left,
        top: rect.top + OVERLAY.top,
        ..rect
    };
    Some(stage.page.known(&format!("window-frame-{window_id}"), rect))
}

fn gesture_of(stage: &Stage, window_id: &str, min_size: ContainerSize) -> WindowGesture {
    WindowGesture {
        window_id: window_id.to_owned(),
        manager: stage.manager.clone(),
        min_size,
        page: Rc::clone(&stage.page) as _,
    }
}

#[test]
fn a_window_dragged_by_its_title_bar() {
    for case in cases("window-drag") {
        let stage = Stage::new(case.argument(0));
        let window_id: String = case.argument(1);
        let layer: Layer = case.argument(3);
        let frame = frame_of(&stage, &window_id, case.argument(2));
        let drag = WindowDrag::new(
            gesture_of(&stage, &window_id, layer.min),
            Rc::clone(&stage.page) as _,
        );
        let left = stage.play(&case.argument::<Vec<Step>>(4), |name, values| match name {
            "down" => drag.press(pointer(values, 0), frame.clone(), stage.page.overlay()),
            "move" => drag.moved(pointer(values, 0)),
            "up" | "cancel" => drag.released(pointer(values, 0)),
            "key" => {
                if values[0] == "Escape" && drag.cancel() {
                    note(stage.lines(), json!(["prevented"]));
                    note(stage.lines(), json!(["stopped"]));
                }
            }
            "blur" => drag.interrupted(),
            "hidden" => {
                if values[0] == true {
                    drag.interrupted();
                }
            }
            "do" => {
                act(&stage.manager, &store::Step(values.to_vec()));
            }
            other => panic!("no step {other}"),
        });
        case.assert_returns(&left);
    }
}

#[test]
fn a_window_snapped_by_the_keys() {
    for case in cases("snap-keys") {
        let stage = Stage::new(case.argument(0));
        let window_id: String = case.argument(1);
        let missing = |name: &str| stage.page.missing.borrow_mut().push(name.to_owned());
        match case.argument::<Option<PixelRect>>(2) {
            Some(rect) => drop(frame_of(&stage, &window_id, rect)),
            None => missing(&format!("window-frame-{window_id}")),
        }
        match case.argument::<Option<PixelRect>>(3) {
            Some(rect) => drop(stage.page.known("window-overlay", rect)),
            None => missing("window-overlay"),
        }
        let left = stage.play(&case.argument::<Vec<Step>>(4), |name, values| match name {
            "snap" => snap_window_by_key(&*stage.page, &stage.manager, &window_id, read(values, 0)),
            "do" => {
                act(&stage.manager, &store::Step(values.to_vec()));
            }
            other => panic!("no step {other}"),
        });
        case.assert_returns(&left);
    }
}

#[test]
fn a_window_resized_by_its_edges() {
    for case in cases("window-resize") {
        let open = json!(["openWindow", { "anchor": "a", "title": "a", "sessionId": null }]);
        let stage = Stage::new(vec![open.as_array().expect("a step").clone()]);
        let layer: Layer = case.argument(1);
        let frame = frame_of(&stage, "w-window-1", case.argument(0));
        let resize = WindowResize::new(
            gesture_of(&stage, "w-window-1", layer.min),
            stage.gate.clone(),
        );
        let left = stage.play(&case.argument::<Vec<Step>>(2), |name, values| {
            match name {
                "down" => stage.took(resize.press(
                    read(values, 0),
                    pointer(values, 1),
                    frame.clone(),
                    stage.page.overlay(),
                )),
                "move" => resize.moved(pointer(values, 0)),
                "up" => resize.released(pointer(values, 0).id),
                "leave" => resize.leave(),
                other => panic!("no step {other}"),
            }
            stage.note_gate();
        });
        case.assert_returns(&left);
    }
}

/// Writes down whether a splitter is dragged, as its component hears it.
fn dragging() -> (Rc<Cell<bool>>, impl Fn(bool)) {
    let is_dragged = Rc::new(Cell::new(false));
    let hears = Rc::clone(&is_dragged);
    (is_dragged, move |now| hears.set(now))
}

#[test]
fn a_seam_between_two_tiles() {
    for case in cases("tile-seam-drag") {
        let stage = Stage::new(case.argument(0));
        let index: usize = case.argument(1);
        let layer: Layer = case.argument(2);
        let draw = || {
            let state = stage.manager.get();
            let part = state.tile_tree_rect;
            let tile_tree = state.tile_tree.clone().expect("tiles");
            let tree_size = ContainerSize {
                width: part.w * OVERLAY.width,
                height: part.h * OVERLAY.height,
            };
            let options = LayoutOptions {
                gap_px: 0.0,
                seam_px: SEAM_PX,
                left: part.x * OVERLAY.width,
                top: part.y * OVERLAY.height,
                min_pane: layer.host_arranged.then_some(layer.min),
            };
            let seam = resolve_tile_layout(&tile_tree, tree_size, options).seams[index].clone();
            SeamPlace {
                seam,
                tile_tree,
                tree_size,
                options,
            }
        };
        let at = RefCell::new(draw());
        let splitter = stage.page.known(
            &format!("tile-splitter-{}", at.borrow().seam.key()),
            OVERLAY,
        );
        let (is_dragged, on_dragging) = dragging();
        let drag = SeamDrag::new(
            stage.manager.clone(),
            layer.min,
            Rc::clone(&stage.page) as _,
            stage.gate.clone(),
            on_dragging,
        );
        let left = stage.play(&case.argument::<Vec<Step>>(3), |name, values| {
            match name {
                "dragged" => {
                    note(stage.lines(), json!(["dragged", is_dragged.get()]));
                    return;
                }
                "draw" => {
                    at.replace(draw());
                    return;
                }
                "down" => stage.took(drag.press(
                    &at.borrow(),
                    pointer(values, 0),
                    Rc::clone(&splitter),
                    stage.page.overlay(),
                )),
                "move" => drag.moved(&at.borrow(), pointer(values, 0)),
                "up" => drag.released(pointer(values, 0).id),
                "double" => {
                    stage.took(drag.make_equal(&at.borrow(), stage.page.overlay().as_ref()))
                }
                "leave" => drag.leave(),
                other => panic!("no step {other}"),
            }
            stage.note_gate();
        });
        case.assert_returns(&left);
    }
}

fn footprint_place(stage: &Stage, case: &Case) -> FootprintPlace {
    let state = stage.manager.get();
    FootprintPlace {
        edge: case.argument::<FootprintEdge>(1),
        tile_tree: state.tile_tree.clone().expect("tiles"),
        tile_tree_rect: state.tile_tree_rect,
        container: OVERLAY_SIZE,
        gap_px: 0.0,
        seam_px: SEAM_PX,
    }
}

#[test]
fn an_outer_edge_of_the_tiles() {
    for case in cases("footprint-drag") {
        let stage = Stage::new(case.argument(0));
        let layer: Layer = case.argument(2);
        let at = RefCell::new(footprint_place(&stage, &case));
        let edge = at.borrow().edge.as_str();
        let resizer = stage
            .page
            .known(&format!("footprint-resizer-{edge}"), OVERLAY);
        let (is_dragged, on_dragging) = dragging();
        let drag = FootprintDrag::new(
            stage.manager.clone(),
            layer.min,
            Rc::clone(&stage.page) as _,
            stage.gate.clone(),
            on_dragging,
        );
        let left = stage.play(&case.argument::<Vec<Step>>(3), |name, values| {
            match name {
                "dragged" => {
                    note(stage.lines(), json!(["dragged", is_dragged.get()]));
                    return;
                }
                "draw" => {
                    at.replace(footprint_place(&stage, &case));
                    return;
                }
                "down" => stage.took(drag.press(
                    &at.borrow(),
                    pointer(values, 0),
                    Rc::clone(&resizer),
                    stage.page.overlay(),
                )),
                "move" => drag.moved(&at.borrow(), pointer(values, 0)),
                "up" => drag.released(pointer(values, 0).id),
                "leave" => drag.leave(),
                other => panic!("no step {other}"),
            }
            stage.note_gate();
        });
        case.assert_returns(&left);
    }
}

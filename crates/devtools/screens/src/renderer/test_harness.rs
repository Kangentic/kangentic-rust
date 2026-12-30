//! A small panel that floats over a preview and fills its empty board with one click: tasks, changes, a long
//! conversation, usage, artifacts. Only a preview draws it.
//!
//! Its texts are plain English in the original too, which has no catalog for the developer tools.

mod lorem;
mod page;
pub mod seeding;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{
    ElementRef, Listener, WebEvent as _, use_element_ref, window, window_size,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    BRAIN, CHART_COLUMN, CHEVRONS_LEFT, FILE_DIFF, FLASK_CONICAL, FOLDER_PLUS, IconData, PLUS,
    WALLPAPER,
};
use wasm_bindgen::JsCast as _;
use web_sys::{HtmlElement, PointerEvent};

use self::page::{HarnessPage, pointer_at, read_collapsed, write_collapsed};
use self::seeding::{
    KNOWLEDGE_GRAPH_SEED_DOCUMENTS, LARGE_CONVERSATION_SEED_TURNS, Seed, Seeding,
    USAGE_DATA_SEED_DAYS,
};
use crate::actions::use_dev_actions;
use crate::icons::{memory_stick, messages_square};

/// How tall the title bar is. The system takes a press there as a move of the window, so a panel under it could
/// never be dragged out again.
const TITLE_BAR_HEIGHT_PX: f64 = 40.0;

/// How far a press goes before it is a drag and not a click.
const HANDLE_DRAG_THRESHOLD_PX: f64 = 4.0;

const PRIMARY_BUTTON_CLASS: &str = "flex items-center gap-1.5 rounded-md bg-accent-emphasis px-3.5 py-2 text-[13px] font-medium text-accent-on hover:bg-accent disabled:opacity-50 transition-colors";
const BUTTON_CLASS: &str = "flex items-center gap-1.5 rounded-md border border-edge bg-surface-raised px-3.5 py-2 text-[13px] font-medium text-fg hover:bg-surface disabled:opacity-50 transition-colors";
const TOGGLE_CLASS: &str = "flex items-center gap-1.5 rounded-md border border-edge bg-surface-raised px-3.5 py-2 text-[13px] font-medium text-fg hover:bg-surface transition-colors aria-pressed:border-warning aria-pressed:text-warning";

const ICON_HANDLE_CLASS: &str = "flex h-9 w-9 items-center justify-center rounded-md bg-surface-hover text-fg-muted hover:text-fg transition-colors select-none cursor-grab active:cursor-grabbing touch-none";
const ROW_HANDLE_CLASS: &str = "group flex items-center gap-2 rounded-md bg-surface-hover pr-2 text-left text-[11px] font-semibold uppercase tracking-wider text-fg-muted hover:text-fg transition-colors select-none cursor-grab active:cursor-grabbing touch-none";

/// The panel's left upper corner in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Corner {
    x: f64,
    y: f64,
}

impl Corner {
    /// Where a panel of this size stays inside the window and below the title bar.
    fn clamped(self, panel: (f64, f64), window: (f64, f64)) -> Self {
        Self {
            x: self.x.max(0.0).min((window.0 - panel.0).max(0.0)),
            y: self
                .y
                .max(TITLE_BAR_HEIGHT_PX)
                .min((window.1 - panel.1).max(TITLE_BAR_HEIGHT_PX)),
        }
    }
}

fn offset_size(panel: &web_sys::Element) -> (f64, f64) {
    let panel = panel.dyn_ref::<HtmlElement>();
    panel.map_or((0.0, 0.0), |panel| {
        (panel.offset_width().into(), panel.offset_height().into())
    })
}

/// What moves the panel, and folds it when it was only clicked.
#[derive(Clone)]
struct Handle {
    panel: ElementRef,
    /// Where the panel was put. Until then it is in the middle of the left edge.
    corner: Signal<Option<Corner>>,
    is_collapsed: Signal<bool>,
    expanded_height: Rc<Cell<Option<f64>>>,
    /// The click after a drag belongs to the drag.
    ignores_click: Rc<Cell<bool>>,
    /// Follows the pointer on the window while it is down.
    drag: Rc<RefCell<Vec<Listener>>>,
}

fn use_handle() -> Handle {
    let panel = use_element_ref();
    let corner = use_signal(|| None);
    let is_collapsed = use_signal(read_collapsed);
    let handle = use_hook(|| Handle {
        panel,
        corner,
        is_collapsed,
        expanded_height: Rc::default(),
        ignores_click: Rc::default(),
        drag: Rc::default(),
    });
    let ends = Rc::clone(&handle.drag);
    use_drop(move || drop(ends.take()));
    handle
}

impl Handle {
    fn press(&self, event: &Event<PointerData>) {
        let Some(panel) = self.panel.get() else {
            return;
        };
        let pressed = event
            .web()
            .and_then(|event| event.dyn_into::<PointerEvent>().ok());
        let (Some(pressed), Some(window)) = (pressed, window()) else {
            return;
        };
        if pressed.button() != 0 {
            return;
        }
        drop(self.drag.take());
        let rect = panel.get_bounding_client_rect();
        let start = pointer_at(&pressed);
        let (offset_x, offset_y) = (start.0 - rect.left(), start.1 - rect.top());
        let pointer_id = pressed.pointer_id();
        let is_same = move |event: &web_sys::Event| {
            let event = event.dyn_ref::<PointerEvent>();
            event.is_some_and(|event| event.pointer_id() == pointer_id)
        };
        let has_moved = Rc::new(Cell::new(false));
        self.ignores_click.set(false);

        let (moves, mut corner) = (Rc::clone(&has_moved), self.corner);
        let follow = move |event: web_sys::Event| {
            if !is_same(&event) {
                return;
            }
            let (x, y) = pointer_at(&event);
            if !moves.get() && (x - start.0).hypot(y - start.1) < HANDLE_DRAG_THRESHOLD_PX {
                return;
            }
            moves.set(true);
            let wanted = Corner {
                x: x - offset_x,
                y: y - offset_y,
            };
            corner.set(Some(wanted.clamped(offset_size(&panel), window_size())));
        };
        let ends = |name| {
            let (handle, has_moved) = (self.clone(), Rc::clone(&has_moved));
            Listener::bubble(&window, name, move |event| {
                if is_same(&event) {
                    handle.ignores_click.set(has_moved.get());
                    drop(handle.drag.take());
                }
            })
        };
        let listeners = vec![
            Listener::bubble(&window, "pointermove", follow),
            ends("pointerup"),
            ends("pointercancel"),
        ];
        self.drag.replace(listeners);
        event.prevent_default();
    }

    fn click(&self) {
        if self.ignores_click.replace(false) {
            return;
        }
        let collapses = !*self.is_collapsed.peek();
        self.fold(collapses);
    }

    /// Folds or opens the panel with its icon where it was.
    fn fold(&self, collapses: bool) {
        let (mut corner, mut is_collapsed) = (self.corner, self.is_collapsed);
        if let Some(panel) = self.panel.get() {
            let rect = panel.get_bounding_client_rect();
            let mut top = rect.top();
            if collapses {
                self.expanded_height.set(Some(offset_size(&panel).1));
            } else if let Some(height) = self.expanded_height.get() {
                top = opened_top(top, height, window_size().1);
            }
            corner.set(Some(Corner {
                x: rect.left(),
                y: top,
            }));
        }
        is_collapsed.set(collapses);
        write_collapsed(collapses);
    }
}

/// Where the top of a panel of this height goes as it opens. Near the lower edge its buttons would be
/// outside the window.
fn opened_top(top: f64, height: f64, window_height: f64) -> f64 {
    top.min((window_height - height).max(TITLE_BAR_HEIGHT_PX))
}

#[component]
pub fn TestHarness() -> Element {
    let actions = use_dev_actions();
    let working = use_signal(HashSet::<Seed>::new);
    let mut is_low_memory = use_signal(|| false);
    let seeding = use_hook(|| Seeding {
        actions,
        page: Rc::new(HarnessPage { working }),
    });
    let seeds = seeding.clone();
    let run = use_callback(move |seed: Seed| {
        let seeding = seeds.clone();
        spawn(async move { seeding.run(seed).await });
    });
    let toggle_low_memory = use_callback(move |()| {
        let (seeding, next) = (seeding.clone(), !is_low_memory());
        spawn(async move {
            if seeding.simulate_low_memory(next).await {
                is_low_memory.set(next);
            }
        });
    });

    let handle = use_handle();
    let is_collapsed = (handle.is_collapsed)();
    let corner = (handle.corner)();
    let (panel, pressed, clicked) = (handle.panel.clone(), handle.clone(), handle);
    let press = use_callback(move |event: Event<PointerData>| pressed.press(&event));
    let click = use_callback(move |()| clicked.click());
    let place = if corner.is_some() {
        ""
    } else {
        "left-6 top-1/2 -translate-y-1/2"
    };
    // Over the title bar the panel still hears the pointer, and does not move the window.
    let mut style = "-webkit-app-region:no-drag".to_owned();
    if let Some(Corner { x, y }) = corner {
        style.push_str(&format!(";left:{x}px;top:{y}px"));
    }

    rsx! {
        div {
            onmounted: move |event| panel.keep(&event),
            class: "fixed z-[2147483600] flex flex-col gap-1.5 rounded-lg border border-edge bg-surface-raised/95 p-1.5 shadow-2xl backdrop-blur {place}",
            style,
            "data-testid": "dev-test-harness",
            "data-collapsed": if is_collapsed { "true" } else { "false" },
            // One button for both, as in the original: it keeps the focus when the panel folds or opens.
            button {
                r#type: "button",
                onpointerdown: move |event| press.call(event),
                onclick: move |_| click.call(()),
                class: if is_collapsed { ICON_HANDLE_CLASS } else { ROW_HANDLE_CLASS },
                "aria-label": if is_collapsed { "Open the test harness" } else { "Collapse the test harness" },
                title: if is_collapsed { "Open the test harness. Drag to move it." } else { "Collapse to the icon. Drag to move (position resets on relaunch)." },
                "data-testid": if is_collapsed { "dev-test-harness-expand" } else { "dev-test-harness-collapse" },
                if is_collapsed {
                    Icon { icon: FLASK_CONICAL, size: 18.0, "aria-hidden": "true" }
                } else {
                    // As large as the folded panel's icon, so the icon stays where it was.
                    span { class: "flex h-9 w-9 flex-shrink-0 items-center justify-center",
                        Icon { icon: FLASK_CONICAL, size: 18.0, "aria-hidden": "true" }
                    }
                    span { class: "flex-1", "Test Harness" }
                    Icon { icon: CHEVRONS_LEFT, size: 14.0, "aria-hidden": "true" }
                }
            }
            if !is_collapsed {
                SeedButton {
                    seed: Seed::Task,
                    working,
                    run,
                    icon: PLUS,
                    label: "Create Task",
                    busy_label: "Creating...",
                    class: PRIMARY_BUTTON_CLASS,
                    test_id: "dev-create-task",
                }
                SeedButton {
                    seed: Seed::Project,
                    working,
                    run,
                    icon: FOLDER_PLUS,
                    label: "Create Project",
                    busy_label: "Creating...",
                    test_id: "dev-create-project",
                }
                SeedButton {
                    seed: Seed::Changes,
                    working,
                    run,
                    icon: FILE_DIFF,
                    label: "Seed File Changes",
                    test_id: "dev-seed-changes",
                    title: "Seed the active project repo with working + staged + committed changes to test the Changes tab",
                }
                SeedButton {
                    seed: Seed::LargeConversation,
                    working,
                    run,
                    icon: messages_square(),
                    label: "Seed Large Conversation",
                    test_id: "dev-seed-large-conversation",
                    title: "Seed {LARGE_CONVERSATION_SEED_TURNS} synthetic transcript turns (append on re-click) and open it in the Conversation viewer",
                }
                SeedButton {
                    seed: Seed::UsageData,
                    working,
                    run,
                    icon: CHART_COLUMN,
                    label: "Seed Usage Data",
                    test_id: "dev-seed-usage-data",
                    title: "Seed {USAGE_DATA_SEED_DAYS} days of realistic multi-agent usage into the usage dashboard's ledgers (re-click appends another batch and the open dashboard animates to it)",
                }
                SeedButton {
                    seed: Seed::Artifacts,
                    working,
                    run,
                    icon: WALLPAPER,
                    label: "Seed Artifacts",
                    test_id: "dev-seed-artifacts",
                    title: "Add a task holding one sample of each kind of file, and open its artifacts",
                }
                button {
                    r#type: "button",
                    onclick: move |_| toggle_low_memory.call(()),
                    "aria-pressed": if is_low_memory() { "true" } else { "false" },
                    class: TOGGLE_CLASS,
                    "data-testid": "dev-simulate-low-memory",
                    title: "Read every host memory sample as low memory, so a running workflow's nudges hold in the memory gate",
                    Icon { icon: memory_stick(), size: 16.0 }
                    if is_low_memory() { "Stop Low Memory" } else { "Simulate Low Memory" }
                }
                SeedButton {
                    seed: Seed::KnowledgeGraph,
                    working,
                    run,
                    icon: BRAIN,
                    label: "Seed Knowledge Graph",
                    test_id: "dev-seed-knowledge-graph",
                    title: "Mirror this project's real index (conversations, vectors, tasks) into the preview, or seed {KNOWLEDGE_GRAPH_SEED_DOCUMENTS} synthetic conversations when this machine has none. The newest chunks are left for the embedding drain.",
                }
            }
        }
    }
}

/// One button, which is off while it works.
#[component]
fn SeedButton(
    seed: Seed,
    working: ReadSignal<HashSet<Seed>>,
    run: Callback<Seed>,
    icon: IconData,
    label: &'static str,
    #[props(default = "Seeding...")] busy_label: &'static str,
    #[props(default = BUTTON_CLASS)] class: &'static str,
    test_id: &'static str,
    #[props(into)] title: Option<String>,
) -> Element {
    let is_busy = use_memo(move || working.read().contains(&seed))();
    rsx! {
        button {
            r#type: "button",
            onclick: move |_| run.call(seed),
            disabled: is_busy,
            class,
            "data-testid": test_id,
            title,
            Icon { icon, size: 16.0 }
            if is_busy { "{busy_label}" } else { "{label}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: (f64, f64) = (1280.0, 800.0);

    fn put(x: f64, y: f64, panel: (f64, f64)) -> (f64, f64) {
        let corner = Corner { x, y }.clamped(panel, WINDOW);
        (corner.x, corner.y)
    }

    #[test]
    fn a_panel_opens_where_its_buttons_stay_in_the_window() {
        assert_eq!(opened_top(100.0, 300.0, 800.0), 100.0);
        assert_eq!(opened_top(700.0, 300.0, 800.0), 500.0);
        // Never into the title bar, also in a window it does not fit in.
        assert_eq!(opened_top(700.0, 900.0, 800.0), 40.0);
    }

    #[test]
    fn a_dragged_panel_stays_in_the_window_and_off_the_title_bar() {
        let panel = (200.0, 300.0);
        assert_eq!(put(20.5, 100.5, panel), (20.5, 100.5));
        assert_eq!(put(-5.0, 3.0, panel), (0.0, 40.0));
        assert_eq!(put(5000.0, 5000.0, panel), (1080.0, 500.0));
        // One that is larger than the window keeps its handle in reach.
        assert_eq!(put(9.0, 90.0, (2000.0, 900.0)), (0.0, 40.0));
    }
}

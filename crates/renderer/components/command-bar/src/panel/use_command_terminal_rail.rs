//! How wide the rail is, and the drag of its edge.
//!
//! A drag writes the width to the element itself. The component is drawn again only when the rail folds or
//! unfolds.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_domain::command_terminal::{
    COMMAND_RAIL_COLLAPSED_WIDTH_PX, COMMAND_RAIL_MAX_WIDTH_PX, COMMAND_RAIL_MIN_WIDTH_PX,
    resolve_rail_width, saved_rail_width,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{CommandTerminalRailState, Number};
use kangentic_ui_common::page::{self, ElementRef, Listener, SizeWatch, WebEvent, is_key, stop};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_board::input::folding_edge_drag::{
    FoldingEdgeDrag, resolve_folding_edge_drag,
};
use kangentic_ui_window_manager::dnd::gesture_page::Pointer;
use kangentic_ui_window_manager::terminal::manager_resize_gate::ManagerResizeGesture;
use kangentic_window_api::messages::config::GetGlobal;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};
use crate::panel::panel_edge_push::{PanelWidthSession, use_panel_width_change};

const COLLAPSED: f64 = COMMAND_RAIL_COLLAPSED_WIDTH_PX.get();
const MIN: f64 = COMMAND_RAIL_MIN_WIDTH_PX.get();
const MAX: f64 = COMMAND_RAIL_MAX_WIDTH_PX.get();

/// Changes the layout so that the terminals keep their picture until they have a new one. It runs the change
/// before it returns.
pub type ChangeLayout = Rc<dyn Fn(Box<dyn FnOnce()>)>;

#[derive(Debug, Clone, Copy, PartialEq)]
struct DraggedRail {
    collapsed: bool,
    /// The width of the rail when it is unfolded.
    width: f64,
}

impl DraggedRail {
    const fn shown_width(self) -> f64 {
        if self.collapsed {
            COLLAPSED
        } else {
            self.width
        }
    }
}

/// Writes the width where the drawing would.
fn apply_rail(rail: &ElementRef, now: DraggedRail) {
    let element = rail
        .get()
        .and_then(|rail| rail.dyn_into::<HtmlElement>().ok());
    if let Some(element) = element {
        let style = element.style();
        let least = if now.collapsed {
            String::new()
        } else {
            format!("{MIN}px")
        };
        // Both are lengths, which every element takes.
        let _ = style.set_property("width", &format!("{}px", now.shown_width()));
        let _ = style.set_property("min-width", &least);
    }
}

struct RailGesture {
    pointer_id: i32,
    start_x: f64,
    start: DraggedRail,
    /// The width that was saved when the drag began.
    saved_width: Number,
    max_width: f64,
    /// How much the terminals can give before they reach their least width.
    spare: f64,
    panel: Option<Rc<dyn PanelWidthSession>>,
    now: Cell<DraggedRail>,
    /// There is none before the pointer moved.
    resize: RefCell<Option<ManagerResizeGesture>>,
    change_layout: ChangeLayout,
    listeners: RefCell<Vec<Listener>>,
}

impl RailGesture {
    fn stop_listening(&self) {
        let listeners = self.listeners.take();
        drop(listeners);
    }

    fn end_resize(&self) {
        let resize = self.resize.take();
        if let Some(resize) = resize {
            resize.end();
        }
    }

    /// Where the pointer has the rail now.
    fn resolve(&self, x: f64) -> DraggedRail {
        let start = self.start.shown_width();
        let step = resolve_folding_edge_drag(FoldingEdgeDrag {
            raw: js::round(start + (x - self.start_x)),
            min_width: MIN,
            max_width: self.max_width,
        });
        let mut now = DraggedRail {
            collapsed: step.collapsed,
            width: step.width,
        };
        if let Some(panel) = &self.panel {
            let wanted = now.shown_width() - start;
            let granted = panel.resize(wanted);
            let from_terminals = if wanted > granted {
                (wanted - granted).min(self.spare)
            } else {
                0.0
            };
            if !now.collapsed {
                now.width = MIN.max(start + granted + from_terminals);
            }
        }
        now
    }
}

/// What the drag of one rail keeps between events.
struct RailDrag {
    page: CommandTerminalPage,
    rail: ElementRef,
    gesture: RefCell<Option<Rc<RailGesture>>>,
    /// What the component draws during a drag.
    dragged: Signal<Option<DraggedRail>>,
    row_width: Signal<f64>,
}

impl RailDrag {
    fn gesture(&self) -> Option<Rc<RailGesture>> {
        self.gesture.borrow().clone()
    }

    fn measure_row(&self) {
        if let Some(row) = self.rail.get().and_then(|rail| rail.parent_element()) {
            let (mut row_width, width) = (self.row_width, f64::from(row.client_width()));
            #[expect(clippy::float_cmp, reason = "both are whole pixels")]
            if *row_width.peek() != width {
                row_width.set(width);
            }
        }
    }

    fn move_to(self: &Rc<Self>, x: f64) {
        let Some(gesture) = self.gesture() else {
            return;
        };
        let is_starting = gesture.resize.borrow().is_none();
        if is_starting {
            let drag = Rc::downgrade(self);
            let resizes = self.page.windows.resizes.gate();
            let resize = resizes.begin("command-terminal-rail", gesture.pointer_id, move || {
                if let Some(drag) = drag.upgrade() {
                    drag.end(true);
                }
            });
            gesture.resize.replace(Some(resize));
        }
        let now = gesture.resolve(x);
        let before = gesture.now.replace(now);
        apply_rail(&self.rail, now);
        if is_starting || before.collapsed != now.collapsed {
            let mut dragged = self.dragged;
            dragged.set(Some(now));
        }
    }

    /// Ends the drag. Without `commit` the rail goes back to where it was.
    fn end(self: &Rc<Self>, commit: bool) {
        let gesture = self.gesture.take();
        let Some(gesture) = gesture else {
            return;
        };
        gesture.stop_listening();
        let (start, now) = (gesture.start, gesture.now.get());
        // The width of a folded rail is the one it was drawn with.
        let ends = if commit { now } else { start };
        apply_rail(&self.rail, ends);
        let drag = Rc::clone(self);
        let change_layout = Rc::clone(&gesture.change_layout);
        let waits_for_terminals = commit && gesture.resize.borrow().is_some();
        let finish = move || {
            let mut dragged = drag.dragged;
            dragged.set(None);
            match &gesture.panel {
                Some(panel) if commit => panel.commit(),
                Some(panel) => panel.cancel(),
                None => {}
            }
            drag.measure_row();
            #[expect(
                clippy::float_cmp,
                reason = "it asks whether the pointer moved the edge"
            )]
            let is_wider = !ends.collapsed && ends.width != start.width;
            if commit && (ends.collapsed != start.collapsed || is_wider) {
                let width = if ends.collapsed {
                    gesture.saved_width
                } else {
                    ends.width.into()
                };
                drag.page
                    .configs
                    .save_command_terminal_rail(CommandTerminalRailState {
                        width: saved_rail_width(Some(width)),
                        collapsed: ends.collapsed,
                    });
            }
            gesture.end_resize();
        };
        if waits_for_terminals {
            change_layout(Box::new(finish));
        } else {
            finish();
        }
    }

    /// Hears the pointer everywhere, and the ways a drag is given up.
    fn listen(self: &Rc<Self>, pointer_id: i32) -> Vec<Listener> {
        let (Some(window), Some(document)) = (page::window(), page::document()) else {
            return Vec::new();
        };
        let ours = move |event: &web_sys::Event| {
            Pointer::of(event).filter(|pointer| pointer.id == pointer_id)
        };
        // The listeners are in the gesture, and that is in here.
        let on = |call: fn(&Rc<Self>, Pointer)| {
            let drag = Rc::downgrade(self);
            move |event: web_sys::Event| {
                if let (Some(drag), Some(pointer)) = (drag.upgrade(), ours(&event)) {
                    call(&drag, pointer);
                }
            }
        };
        let blurred = Rc::downgrade(self);
        let pressed = Rc::downgrade(self);
        vec![
            Listener::bubble(
                &window,
                "pointermove",
                on(|drag, pointer| drag.move_to(pointer.x)),
            ),
            Listener::bubble(&window, "pointerup", on(|drag, _| drag.end(true))),
            Listener::bubble(&window, "pointercancel", on(|drag, _| drag.end(false))),
            Listener::bubble(&window, "blur", move |_| {
                if let Some(drag) = blurred.upgrade() {
                    drag.end(false);
                }
            }),
            Listener::capture(&document, "keydown", move |event| {
                let drag = pressed.upgrade().filter(|_| is_key(&event, "Escape"));
                if let Some(drag) = drag.filter(|drag| drag.gesture.borrow().is_some()) {
                    event.prevent_default();
                    event.stop_immediate_propagation();
                    drag.end(false);
                }
            }),
        ]
    }

    /// The rail is gone, and its drag holds nothing any more.
    fn leave(&self) {
        let gesture = self.gesture.take();
        if let Some(gesture) = gesture {
            gesture.stop_listening();
            if let Some(panel) = &gesture.panel {
                panel.cancel();
            }
            gesture.end_resize();
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct CommandTerminalRailWidth {
    pub collapsed: bool,
    pub width: f64,
    pub resizing: bool,
    pub on_edge_pointer_down: Callback<PointerEvent>,
    pub toggle: Callback<()>,
}

/// `rail` is the element of the rail, whose parent holds the terminals too. They keep `terminals_min_width`.
pub fn use_command_terminal_rail(
    rail: &ElementRef,
    change_layout: &ChangeLayout,
    terminals_min_width: f64,
) -> CommandTerminalRailWidth {
    let page = use_command_terminal_page();
    let saved = use_store(page.configs.store(), |state| {
        state.config.command_terminal_rail
    });
    let dragged = use_signal(|| None::<DraggedRail>);
    let row_width = use_signal(|| 0.0);
    let panel_width = use_panel_width_change();
    let drag = use_hook(|| {
        Rc::new(RailDrag {
            page: page.clone(),
            rail: rail.clone(),
            gesture: RefCell::default(),
            dragged,
            row_width,
        })
    });

    use_effect_on((), {
        let drag = Rc::clone(&drag);
        move |()| {
            let row = drag.rail.get().and_then(|rail| rail.parent_element())?;
            let measure = move || {
                if drag.gesture.borrow().is_none() {
                    drag.measure_row();
                }
            };
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&row);
            Some(watch)
        }
    });
    // Another window may have moved its rail since this one read the settings.
    use_effect_on((), {
        let drag = Rc::clone(&drag);
        move |()| {
            let life = Life::default();
            let (page, asked) = (page.clone(), page.ask(GetGlobal {}));
            let is_over = life.clone();
            drop(page.clone().start(async move {
                let Ok(global) = asked.await else {
                    return;
                };
                if is_over.is_over() || drag.gesture.borrow().is_some() {
                    return;
                }
                let fresh = global.command_terminal_rail;
                if page.configs.get().config.command_terminal_rail != fresh {
                    page.configs.set(|state| {
                        state.adopt_command_terminal_rail(CommandTerminalRailState {
                            width: saved_rail_width(Some(fresh.width)),
                            collapsed: fresh.collapsed,
                        });
                    });
                }
            }));
            life.end_on_drop()
        }
    });

    let now = dragged();
    let collapsed = now.map_or(saved.collapsed, |now| now.collapsed);
    let width = now.map_or_else(
        || resolve_rail_width(saved, row_width().into(), terminals_min_width.into()).get(),
        DraggedRail::shown_width,
    );
    // What is drawn is where the pointer was when the rail folded. It may be further by now.
    use_effect_on(now, {
        let drag = Rc::clone(&drag);
        move |_| {
            if let Some(gesture) = drag.gesture() {
                apply_rail(&drag.rail, gesture.now.get());
            }
        }
    });
    use_effect_on((), {
        let drag = Rc::clone(&drag);
        move |()| Subscription::new(move || drag.leave())
    });

    let on_edge_pointer_down = use_callback({
        let (drag, panel_width) = (Rc::clone(&drag), panel_width.clone());
        let change_layout = Rc::clone(change_layout);
        move |event: PointerEvent| {
            let pointer = event.web().and_then(|event| Pointer::of(&event));
            let is_free = drag.gesture.borrow().is_none();
            let Some(pointer) = pointer.filter(|pointer| pointer.button == 0 && is_free) else {
                return;
            };
            stop(&event);
            event.prevent_default();
            let row_width = *row_width.peek();
            let room = if row_width > 0.0 {
                row_width - terminals_min_width
            } else {
                MAX
            };
            let panel = panel_width.as_ref().and_then(|panel| panel.begin(false));
            let start = DraggedRail { collapsed, width };
            let gesture = RailGesture {
                pointer_id: pointer.id,
                start_x: pointer.x,
                start,
                saved_width: saved.width,
                max_width: if panel.is_some() {
                    MAX
                } else {
                    MIN.max(MAX.min(room))
                },
                spare: (room - width).max(0.0),
                panel,
                now: Cell::new(start),
                resize: RefCell::default(),
                change_layout: Rc::clone(&change_layout),
                listeners: RefCell::new(drag.listen(pointer.id)),
            };
            drag.gesture.replace(Some(Rc::new(gesture)));
        }
    });
    let toggle = use_callback({
        let change_layout = Rc::clone(change_layout);
        move |()| {
            let next = CommandTerminalRailState {
                width: saved_rail_width(Some(saved.width)),
                collapsed: !saved.collapsed,
            };
            let shown = drag.rail.get();
            let shown_now = shown.map_or(width, |rail| rail.get_bounding_client_rect().width());
            let shown_next = if next.collapsed {
                COLLAPSED
            } else {
                next.width.get()
            };
            let panel = panel_width.as_ref().and_then(|panel| panel.begin(true));
            let drag = Rc::clone(&drag);
            change_layout(Box::new(move || {
                if let Some(panel) = panel {
                    panel.resize(shown_next - shown_now);
                    panel.commit();
                    drag.measure_row();
                }
                drag.page.configs.save_command_terminal_rail(next);
            }));
        }
    });
    CommandTerminalRailWidth {
        collapsed,
        width,
        resizing: now.is_some(),
        on_edge_pointer_down,
        toggle,
    }
}

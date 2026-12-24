//! Keeps the Browser panes of the Command Terminals. A pane lives here and not in its terminal's window, so its page
//! stays when the panel hides or its window moves. It is laid over the place its window has for it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_domain::browser::{
    is_command_terminal_browser_owner, parse_command_terminal_browser_owner,
};
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::{BrowserPaneVisibility, PopOutDescriptor, PopOutTaskParams};
use kangentic_ui_common::Portal;
use kangentic_ui_common::page::{self, ElementRef, Frame, Listener, Timeout, use_element_ref};
use kangentic_ui_hooks::reactive::{Live, use_live, use_store};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::sessions::SessionField;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::command_terminal_browser::{
    COMMAND_TERMINAL_BROWSER_SLOT_ATTRIBUTE, COMMAND_TERMINAL_BROWSER_SLOT_EVENT,
    is_command_terminal_panel_detached, use_command_terminal_browser_bridge,
};
use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};
use crate::elsewhere::CommandTerminalBrowserPane;
use crate::swap_drag::SWAP_FLOAT_TEST_ID;

/// How often a pane looks for a place while it has none.
const HIDDEN_POLL_MS: i32 = 250;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// Where a pane is before it had a place, so that its page has a size.
const UNPLACED: Area = Area {
    left: 0.0,
    top: 0.0,
    width: 1024.0,
    height: 768.0,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct HostedPane {
    owner_key: String,
    project_id: String,
    slot: String,
}

/// Opens and closes the panes that agents ask for. It draws nothing.
#[component]
pub fn CommandTerminalBrowserBridge(#[props(!optional)] scope_project_id: Option<String>) -> Element {
    use_command_terminal_browser_bridge(scope_project_id.as_deref());
    VNode::empty()
}

/// The panes this window has. The window of a detached panel has those of its project, and the main window the rest.
fn hosted_panes(
    page: &CommandTerminalPage,
    owner_keys: &[String],
    scope_project_id: Option<&str>,
) -> Vec<HostedPane> {
    let pop_outs = page.windows.pop_outs.get();
    let mut panes = Vec::new();
    for owner_key in owner_keys {
        let Some(owner) = parse_command_terminal_browser_owner(owner_key) else {
            continue;
        };
        let is_elsewhere = match scope_project_id {
            Some(scope) => owner.project_id != scope,
            None => is_command_terminal_panel_detached(page, owner.project_id),
        };
        let own_window = PopOutDescriptor::Browser(PopOutTaskParams {
            task_id: owner_key.clone(),
            project_id: owner.project_id.to_owned(),
        });
        if !is_elsewhere && !pop_outs.is_open(&own_window) {
            panes.push(HostedPane {
                owner_key: owner_key.clone(),
                project_id: owner.project_id.to_owned(),
                slot: owner.slot.to_owned(),
            });
        }
    }
    panes
}

#[component]
pub fn CommandTerminalBrowserHost(#[props(!optional)] scope_project_id: Option<String>) -> Element {
    let page = use_command_terminal_page();
    let owner_keys = use_store(page.sessions.store(), |state| {
        let owners = state.browser_open_tasks.union(&state.browser_held_tasks);
        let owners = owners.filter(|key| is_command_terminal_browser_owner(key));
        let mut keys: Vec<String> = owners.cloned().collect();
        keys.sort_by(|first, second| js::compare_units(first, second));
        keys
    });
    let panes = use_store(&page.windows.pop_outs, {
        let page = page.clone();
        move |_| hosted_panes(&page, &owner_keys, scope_project_id.as_deref())
    });
    let mounted = use_hook(|| Rc::new(RefCell::new(panes.clone())));
    // The panes of a window that closes go with it, and not before.
    if !page.windows.closing.is_closing() {
        mounted.replace(panes);
    }
    let panes = mounted.borrow().clone();
    if panes.is_empty() {
        return VNode::empty();
    }
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| rsx! {
                div {
                    class: "fixed inset-0 z-[46] pointer-events-none",
                    "data-testid": "command-terminal-browser-host",
                    ..portal,
                    for pane in panes.clone() {
                        HostedBrowserPane { key: "{pane.owner_key}", pane }
                    }
                }
            },
        }
    }
}

/// The session a pane belongs to, and the folder that one works in.
#[derive(Clone, PartialEq)]
struct Binding {
    session_id: String,
    cwd: String,
}

#[component]
fn HostedBrowserPane(pane: HostedPane) -> Element {
    let page = use_command_terminal_page();
    let live = use_store(page.sessions.store(), {
        let pane = pane.clone();
        move |state| {
            let session = find_live_command_terminal_session(&state.sessions, &pane.project_id, &pane.slot)?;
            Some(Binding {
                session_id: session.id.clone(),
                cwd: resolve_project_root(&session.cwd).to_owned(),
            })
        }
    });
    // The pane keeps its last session while a new one starts.
    let last = use_hook(|| Rc::new(RefCell::new(None::<Binding>)));
    if live.is_some() {
        last.replace(live);
    }
    let frame = use_element_ref();
    let is_showing = use_placement(&page, &frame, &pane.owner_key);
    let binding = last.borrow().clone();
    let Some(binding) = binding else {
        return VNode::empty();
    };
    let visibility = if is_showing {
        BrowserPaneVisibility::Showing
    } else {
        BrowserPaneVisibility::Hidden
    };
    let content = page.others.browser_pane(CommandTerminalBrowserPane {
        session_id: binding.session_id,
        owner_key: pane.owner_key.clone(),
        cwd: binding.cwd,
        project_id: pane.project_id.clone(),
        visibility,
    });
    rsx! {
        div {
            onmounted: move |event| frame.keep(&event),
            class: "fixed overflow-hidden",
            // Placement writes these from here on. They never change here, so no drawing writes them again.
            left: pixels(UNPLACED.left),
            top: pixels(UNPLACED.top),
            width: pixels(UNPLACED.width),
            height: pixels(UNPLACED.height),
            opacity: "0",
            pointer_events: "none",
            "data-testid": "command-terminal-browser-pane",
            "data-owner-key": pane.owner_key,
            "data-visibility": if is_showing { "showing" } else { "hidden" },
            "aria-hidden": (!is_showing).then_some("true"),
            "inert": (!is_showing).then_some(""),
            {content}
        }
    }
}

fn pixels(length: f64) -> String {
    format!("{length}px")
}

fn write(element: &HtmlElement, name: &str, value: &str) {
    let style = element.style();
    if style.get_property_value(name).as_deref() != Ok(value) {
        // Fails only for a style that cannot be written, such as a computed one.
        let _ = style.set_property(name, value);
    }
}

fn find(selector: &str) -> Option<HtmlElement> {
    let found = page::document()?.query_selector(selector).ok()??;
    found.dyn_into().ok()
}

/// Lays one pane over its place in a window, on each frame while there is one.
struct Placement {
    page: CommandTerminalPage,
    pane: ElementRef,
    /// Finds the place.
    selector: String,
    area: Cell<Area>,
    was_showing: Cell<Option<bool>>,
    is_showing: Live<bool>,
    frame: RefCell<Option<Frame>>,
    timer: RefCell<Option<Timeout>>,
    is_over: Cell<bool>,
}

impl Placement {
    fn tick(self: &Rc<Self>) {
        let frame = self.frame.take();
        drop(frame);
        let place = find(&self.selector);
        let shown_area = place.as_ref().and_then(area_to_show);
        let is_showing = shown_area.is_some();
        if let Some(area) = shown_area {
            self.area.set(area);
        }
        let pane = self.pane.get();
        if let Some(pane) = pane.and_then(|pane| pane.dyn_into::<HtmlElement>().ok()) {
            let area = self.area.get();
            write(&pane, "left", &pixels(area.left));
            write(&pane, "top", &pixels(area.top));
            write(&pane, "width", &pixels(area.width));
            write(&pane, "height", &pixels(area.height));
            write(&pane, "opacity", if is_showing { "1" } else { "0" });
            // The page would take the pointer from a drag that passes over it.
            let takes_pointer = is_showing && !is_dragging();
            let pointer_events = if takes_pointer { "auto" } else { "none" };
            write(&pane, "pointer-events", pointer_events);
        }
        if self.was_showing.replace(Some(is_showing)) != Some(is_showing) {
            self.is_showing.set(|showing| showing.0 = is_showing);
        }
        if place.is_some() {
            let next = Rc::downgrade(self);
            self.frame.replace(Frame::new(move || {
                if let Some(placement) = next.upgrade() {
                    placement.tick();
                }
            }));
        }
        if self.timer.borrow().is_none() {
            let next = Rc::downgrade(self);
            self.timer.replace(Timeout::new(HIDDEN_POLL_MS, move || {
                if let Some(placement) = next.upgrade() {
                    let timer = placement.timer.take();
                    drop(timer);
                    placement.tick();
                }
            }));
        }
    }

    /// Looks again once what changes now is on the page.
    fn tick_soon(self: &Rc<Self>) {
        let placement = Rc::clone(self);
        self.page.window.spawn(Box::pin(async move {
            if !placement.is_over.get() {
                placement.tick();
            }
        }));
    }
}

/// Where the place is, unless it has no size, is out of reach or floats in a swap.
fn area_to_show(place: &HtmlElement) -> Option<Area> {
    let rect = place.get_bounding_client_rect();
    let has_size = rect.width() > 0.0 && rect.height() > 0.0;
    let is_inert = matches!(place.closest("[inert]"), Ok(Some(_)));
    let is_swapping = || find(&format!("[data-testid=\"{SWAP_FLOAT_TEST_ID}\"]")).is_some();
    if !has_size || is_inert || is_swapping() {
        return None;
    }
    Some(Area {
        left: rect.left(),
        top: rect.top(),
        width: rect.width(),
        height: rect.height(),
    })
}

/// Whether a drag of the panel or of a window goes on. It keeps the text of the page from being selected.
fn is_dragging() -> bool {
    let body = page::document().and_then(|document| document.body());
    body.is_some_and(|body| body.style().get_property_value("user-select").as_deref() == Ok("none"))
}

/// Places the pane, and gives whether it shows.
fn use_placement(page: &CommandTerminalPage, pane: &ElementRef, owner_key: &str) -> bool {
    let is_showing = use_hook(Live::<bool>::default);
    let (page, pane, showing) = (page.clone(), pane.clone(), is_showing.clone());
    use_effect_on(owner_key.to_owned(), move |owner_key| {
        let placement = Rc::new(Placement {
            page: page.clone(),
            pane,
            // An owner's key has no quote and no backslash in it, so nothing needs an escape.
            selector: format!("[{COMMAND_TERMINAL_BROWSER_SLOT_ATTRIBUTE}=\"{owner_key}\"]"),
            area: Cell::new(UNPLACED),
            was_showing: Cell::new(None),
            is_showing: showing,
            frame: RefCell::default(),
            timer: RefCell::default(),
            is_over: Cell::new(false),
        });
        placement.tick();
        let slots = page::window().map(|window| {
            let placement = Rc::clone(&placement);
            Listener::bubble(&window, COMMAND_TERMINAL_BROWSER_SLOT_EVENT, move |_| {
                placement.tick_soon();
            })
        });
        let windows = page.windows.layers.command.store().subscribe({
            let placement = Rc::clone(&placement);
            move |_, _| placement.tick_soon()
        });
        let panel = page.sessions.store().subscribe({
            let placement = Rc::clone(&placement);
            move |_, changed| {
                if changed.contains(&SessionField::CommandBarVisible) {
                    placement.tick_soon();
                }
            }
        });
        Subscription::new(move || {
            placement.is_over.set(true);
            let (frame, timer) = (placement.frame.take(), placement.timer.take());
            drop((frame, timer, slots, windows, panel));
        })
    });
    use_live(&is_showing)
}

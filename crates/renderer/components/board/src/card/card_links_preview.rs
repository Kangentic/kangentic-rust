//! Shows a workflow's links around a card while the pointer rests on it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_ui_common::page::{ElementRef, Listener, Timeout, document, window};
use kangentic_ui_stores::workflows::Workflows;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_board::board::board_workflow::BoardWorkflow;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, PointerEvent};

use crate::board_page::use_board_page;

/// How long the pointer rests on a card before its links show.
pub const LINKS_PREVIEW_DWELL_MS: i32 = 400;

/// How long a dropped card takes to land.
const DROP_LANDING_MS: i32 = 300;

struct Preview {
    card: WebElement,
    workflows: Workflows,
    task_id: String,
    home_project_id: String,
    workflow_id: String,
    timer: RefCell<Option<Timeout>>,
    /// One for each time the button went up, as the original keeps no hold of them.
    landings: RefCell<Vec<Timeout>>,
    /// Hears the button go up anywhere, from the press on.
    release: RefCell<Vec<Listener>>,
    hovering: Cell<bool>,
    pressed: Cell<bool>,
}

impl Preview {
    fn end(&self) {
        if self.hovering.replace(false) {
            self.workflows.end_preview(&self.task_id);
        }
    }

    fn up(self: &Rc<Self>, event: &PointerEvent) {
        self.pressed.set(false);
        if !self.hovering.get() {
            return;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a place in the window is a small number"
        )]
        let (x, y) = (event.client_x() as f32, event.client_y() as f32);
        let this = Rc::clone(self);
        let landing = Timeout::new(DROP_LANDING_MS, move || {
            let under = document().and_then(|document| document.element_from_point(x, y));
            let is_on_card = under.is_some_and(|under| this.card.contains(Some(&under)));
            if !this.card.is_connected() || !is_on_card {
                this.end();
            }
        });
        self.landings.borrow_mut().extend(landing);
    }

    fn down(self: &Rc<Self>, event: &PointerEvent) {
        self.timer.take();
        if event.button() != 0 {
            return;
        }
        self.pressed.set(true);
        let Some(window) = window() else {
            return;
        };
        let listen = |name| {
            let this = Rc::clone(self);
            Listener::capture(&window, name, move |event| {
                if let Some(event) = event.dyn_ref::<PointerEvent>() {
                    this.up(event);
                }
                this.release.take();
            })
        };
        let listeners = vec![listen("pointerup"), listen("pointercancel")];
        self.release.replace(listeners);
    }

    fn enter(self: &Rc<Self>, event: &PointerEvent) {
        if event.pointer_type() != "mouse" || self.pressed.get() || event.buttons() != 0 {
            return;
        }
        self.hovering.set(true);
        let this = Rc::clone(self);
        self.timer
            .replace(Timeout::new(LINKS_PREVIEW_DWELL_MS, move || {
                let shown = this.workflows.preview_links(
                    &this.task_id,
                    &this.home_project_id,
                    &this.workflow_id,
                );
                drop(shown);
            }));
    }

    fn leave(&self) {
        self.timer.take();
        if self.hovering.get() && !self.pressed.get() {
            self.end();
        }
    }
}

/// Stops all of it when it is dropped.
struct Running {
    preview: Rc<Preview>,
    _listeners: Vec<Listener>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.preview.release.take();
        self.preview.timer.take();
        self.preview.landings.take();
        self.preview.end();
    }
}

/// `useCardLinksPreview`. `anchor` is an element inside the card.
pub fn use_card_links_preview(
    anchor: &ElementRef,
    task_id: &str,
    workflow: Option<&BoardWorkflow>,
    is_on: bool,
) {
    let page = use_board_page();
    let links = workflow
        .filter(|workflow| workflow.has_links)
        .map(|workflow| {
            (
                workflow.home_project_id.clone(),
                workflow.workflow_id.clone(),
            )
        });
    let anchor = anchor.clone();
    let of = (task_id.to_owned(), is_on, links);
    use_effect_on(of, move |(task_id, is_on, links)| {
        let (home_project_id, workflow_id) = links.clone().filter(|_| *is_on)?;
        let card = anchor.get()?.closest("[data-task-id]").ok()??;
        let preview = Rc::new(Preview {
            card: card.clone(),
            workflows: page.workflows.clone(),
            task_id: task_id.clone(),
            home_project_id,
            workflow_id,
            timer: RefCell::default(),
            landings: RefCell::default(),
            release: RefCell::default(),
            hovering: Cell::default(),
            pressed: Cell::default(),
        });
        let listen = |name, call: fn(&Rc<Preview>, &PointerEvent)| {
            let preview = Rc::clone(&preview);
            Listener::bubble(&card, name, move |event| {
                if let Some(event) = event.dyn_ref::<PointerEvent>() {
                    call(&preview, event);
                }
            })
        };
        let listeners = vec![
            listen("pointerenter", Preview::enter),
            listen("pointerleave", |preview, _| preview.leave()),
            listen("pointerdown", Preview::down),
        ];
        Some(Running {
            preview,
            _listeners: listeners,
        })
    });
}

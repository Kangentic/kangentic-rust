//! Mark mode's canvas over the page.
//!
//! A press that moves a little draws a stroke. One that does not is a click, which picks the page's element under
//! it. A move with nothing pressed is a hover. The wheel and a drag with the middle button scroll the page.
//!
//! The canvas shows a stroke only until the page draws it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::artifacts::marks::moved_past_slop;
use kangentic_ui_common::page::{ElementRef, SizeWatch};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::app::BrowserApp;

/// In the app's pixels, from the corner of the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DrawPoint {
    pub x: f64,
    pub y: f64,
}

pub type Stroke = Vec<DrawPoint>;

pub(crate) const STROKE_COLOR: &str = "#ff3b3b";
pub(crate) const STROKE_WIDTH: f64 = 3.0;

/// `PointerEvent.button`, and the left one in `PointerEvent.buttons`.
const LEFT_BUTTON: i16 = 0;
const LEFT_BUTTON_FLAG: u16 = 1;
const MIDDLE_BUTTON: i16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChordedChange {
    Start,
    End,
}

/// What a move does to a press while another button is held. The left button then goes down and up in moves, and
/// no press or lift is told.
#[must_use]
pub fn chorded_stroke_change(is_pressed: bool, button: i16, buttons: u16) -> Option<ChordedChange> {
    let left_is_held = buttons & LEFT_BUTTON_FLAG != 0;
    match (button == LEFT_BUTTON, is_pressed, left_is_held) {
        (true, false, true) => Some(ChordedChange::Start),
        (true, true, false) => Some(ChordedChange::End),
        _ => None,
    }
}

/// What the pane does with what is drawn.
pub trait DrawingHost {
    fn on_stroke_start(&self);
    /// Takes a finished stroke. The canvas drops it when this ends, and by then the page draws it.
    fn on_stroke_end(&self, stroke: Stroke) -> LocalBoxFuture<'static, ()>;
    /// A press that never moved, where it began.
    fn on_click(&self, point: DrawPoint);
    /// The pointer moved with nothing pressed, or left the canvas.
    fn on_hover(&self, point: Option<DrawPoint>);
    /// Moved with the middle button held, now at `point`.
    fn on_middle_drag(&self, delta_x: f64, delta_y: f64, point: DrawPoint);
}

/// The canvas on the page.
pub trait DrawingCanvas {
    /// The canvas gets every event of this pointer until it is released.
    fn capture(&self, pointer_id: i32);
    fn release(&self, pointer_id: i32);
    fn draw(&self, strokes: &[Shared<Stroke>]);
}

/// An event of a pointer on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer {
    pub id: i32,
    pub button: i16,
    pub buttons: u16,
    pub point: DrawPoint,
    /// `pointerup`, and not a cancel or a leave.
    pub is_lift: bool,
}

struct Inner {
    app: BrowserApp,
    host: Rc<dyn DrawingHost>,
    canvas: Rc<dyn DrawingCanvas>,
    is_enabled: Cell<bool>,
    strokes: RefCell<Vec<Shared<Stroke>>>,
    /// The stroke under way, which is the last one of `strokes`.
    drawing: RefCell<Option<Shared<Stroke>>>,
    /// Where a left press began, until it is a stroke or a click.
    press_start: Cell<Option<DrawPoint>>,
    /// The last point of a drag with the middle button.
    middle_last: Cell<Option<DrawPoint>>,
}

/// The strokes of one canvas and the press on it. A clone is the same one.
#[derive(Clone)]
pub struct DrawingOverlay(Rc<Inner>);

impl DrawingOverlay {
    #[must_use]
    pub fn new(app: BrowserApp, host: Rc<dyn DrawingHost>, canvas: Rc<dyn DrawingCanvas>) -> Self {
        Self(Rc::new(Inner {
            app,
            host,
            canvas,
            is_enabled: Cell::default(),
            strokes: RefCell::default(),
            drawing: RefCell::default(),
            press_start: Cell::default(),
            middle_last: Cell::default(),
        }))
    }

    /// What the canvas shows now.
    #[must_use]
    pub fn strokes(&self) -> Vec<Stroke> {
        let strokes = self.0.strokes.borrow();
        strokes.iter().map(|stroke| Stroke::clone(stroke)).collect()
    }

    /// Turns drawing on or off, and forgets a press under way.
    ///
    /// Its stroke stays on the canvas for good, as in the original.
    pub fn enable(&self, is_enabled: bool) {
        self.0.is_enabled.set(is_enabled);
        self.0.drawing.replace(None);
        self.0.press_start.set(None);
        self.0.middle_last.set(None);
    }

    fn change_strokes(&self, change: impl FnOnce(&mut Vec<Shared<Stroke>>)) {
        change(&mut self.0.strokes.borrow_mut());
        self.0.canvas.draw(&self.0.strokes.borrow());
    }

    pub fn pointer_down(&self, pointer: Pointer) {
        if !self.0.is_enabled.get() {
            return;
        }
        let begins = match pointer.button {
            MIDDLE_BUTTON => &self.0.middle_last,
            LEFT_BUTTON => &self.0.press_start,
            _ => return,
        };
        begins.set(Some(pointer.point));
        self.0.canvas.capture(pointer.id);
    }

    pub fn pointer_move(&self, pointer: Pointer) {
        let Inner { host, .. } = &*self.0;
        if !self.0.is_enabled.get() {
            return;
        }
        let point = pointer.point;
        if let Some(last) = self.0.middle_last.get() {
            self.0.middle_last.set(Some(point));
            host.on_middle_drag(point.x - last.x, point.y - last.y, point);
            return;
        }
        let drawing = self.0.drawing.borrow().clone();
        let press_start = self.0.press_start.get();
        let is_pressed = drawing.is_some() || press_start.is_some();
        match chorded_stroke_change(is_pressed, pointer.button, pointer.buttons) {
            Some(ChordedChange::Start) => return self.pointer_down(pointer),
            Some(ChordedChange::End) => return self.pointer_up(pointer),
            None => {}
        }
        if let Some(drawing) = drawing {
            let longer = drawing.with(|stroke| stroke.push(point));
            self.0.drawing.replace(Some(longer.clone()));
            self.change_strokes(|strokes| {
                if let Some(last) = strokes.last_mut() {
                    *last = longer;
                }
            });
        } else if let Some(start) = press_start {
            if moved_past_slop(start.x, start.y, point.x, point.y) {
                self.start_stroke(start, point);
            }
        } else {
            host.on_hover(Some(point));
        }
    }

    fn start_stroke(&self, start: DrawPoint, point: DrawPoint) {
        let started = Shared::new(vec![start, point]);
        self.0.drawing.replace(Some(started.clone()));
        self.change_strokes(|strokes| strokes.push(started));
        self.0.host.on_hover(None);
        self.0.host.on_stroke_start();
    }

    /// Also for a pointer that was cancelled.
    pub fn pointer_up(&self, pointer: Pointer) {
        let Inner {
            app, host, canvas, ..
        } = &*self.0;
        if self.0.middle_last.take().is_some() {
            canvas.release(pointer.id);
            return;
        }
        let press_start = self.0.press_start.take();
        let finished = self.0.drawing.take();
        let Some(finished) = finished else {
            if let Some(press_start) = press_start {
                canvas.release(pointer.id);
                // A lift outside the canvas is no click on the page.
                if pointer.is_lift {
                    host.on_click(press_start);
                }
            }
            return;
        };
        let taken = host.on_stroke_end(Stroke::clone(&finished));
        let overlay = self.clone();
        // The original also reports a failure here. Nothing that takes a stroke can fail in the port.
        drop(app.start(async move {
            taken.await;
            overlay.change_strokes(|strokes| strokes.retain(|stroke| *stroke != finished));
        }));
        canvas.release(pointer.id);
    }

    pub fn pointer_leave(&self, pointer: Pointer) {
        self.0.host.on_hover(None);
        self.pointer_up(pointer);
    }
}

/// Draws one stroke in the color and the width that are set.
pub(crate) fn trace_stroke(context: &CanvasRenderingContext2d, stroke: &[DrawPoint]) {
    let Some((first, rest)) = stroke.split_first() else {
        return;
    };
    context.begin_path();
    context.move_to(first.x, first.y);
    for point in rest {
        context.line_to(point.x, point.y);
    }
    context.stroke();
}

/// [`DrawingCanvas`] on the page.
#[derive(Clone, PartialEq)]
pub struct PageOverlay(pub ElementRef);

impl PageOverlay {
    fn canvas(&self) -> Option<HtmlCanvasElement> {
        self.0.get()?.dyn_into().ok()
    }

    /// Makes the canvas as large as its box, which also empties it.
    fn fit(&self) {
        let Some(canvas) = self.canvas() else {
            return;
        };
        let rect = canvas.get_bounding_client_rect();
        if rect.width() == 0.0 || rect.height() == 0.0 {
            return;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a box on the screen, rounded down as the original does"
        )]
        let size = (rect.width() as u32, rect.height() as u32);
        canvas.set_width(size.0);
        canvas.set_height(size.1);
    }

    /// Where a mouse or a pointer is, from the canvas's corner.
    #[must_use]
    pub fn point_of(&self, event: &web_sys::Event) -> Option<DrawPoint> {
        let rect = self.canvas()?.get_bounding_client_rect();
        // `web-sys` cuts off the fraction the browser gives.
        let read = |name: &str| js_sys::Reflect::get(event, &name.into()).ok()?.as_f64();
        Some(DrawPoint {
            x: read("clientX")? - rect.left(),
            y: read("clientY")? - rect.top(),
        })
    }

    #[must_use]
    pub fn pointer_of(&self, event: &web_sys::Event) -> Option<Pointer> {
        let point = self.point_of(event)?;
        let event = event.dyn_ref::<web_sys::PointerEvent>()?;
        Some(Pointer {
            id: event.pointer_id(),
            button: event.button(),
            buttons: event.buttons(),
            point,
            is_lift: event.type_() == "pointerup",
        })
    }
}

impl DrawingCanvas for PageOverlay {
    fn capture(&self, pointer_id: i32) {
        if let Some(canvas) = self.canvas() {
            // Fails only for a pointer that is gone again.
            let _ = canvas.set_pointer_capture(pointer_id);
        }
    }

    fn release(&self, pointer_id: i32) {
        if let Some(canvas) = self.canvas() {
            // Fails when the browser let go of it before.
            let _ = canvas.release_pointer_capture(pointer_id);
        }
    }

    fn draw(&self, strokes: &[Shared<Stroke>]) {
        let Some(canvas) = self.canvas() else {
            return;
        };
        let context = canvas.get_context("2d").ok().flatten();
        let Some(context) = context.and_then(|context| context.dyn_into::<CanvasRenderingContext2d>().ok())
        else {
            return;
        };
        context.clear_rect(0.0, 0.0, canvas.width().into(), canvas.height().into());
        context.set_stroke_style_str(STROKE_COLOR);
        context.set_line_width(STROKE_WIDTH);
        context.set_line_cap("round");
        context.set_line_join("round");
        for stroke in strokes {
            trace_stroke(&context, stroke);
        }
    }
}

/// `useDrawingOverlay`. The component hands the canvas's events to what comes back.
pub fn use_drawing_overlay(
    app: &BrowserApp,
    canvas: &PageOverlay,
    is_enabled: bool,
    host: impl FnOnce() -> Rc<dyn DrawingHost>,
) -> DrawingOverlay {
    let overlay = use_hook(|| DrawingOverlay::new(app.clone(), host(), Rc::new(canvas.clone())));
    let fits = canvas.clone();
    use_effect_on((), move |()| {
        fits.fit();
        let watched = fits.0.get();
        let watch = SizeWatch::new(move || fits.fit());
        if let (Some(watch), Some(canvas)) = (&watch, watched) {
            watch.watch(&canvas);
        }
        watch
    });
    let enables = overlay.clone();
    use_effect_on(is_enabled, move |is_enabled| enables.enable(*is_enabled));
    overlay
}

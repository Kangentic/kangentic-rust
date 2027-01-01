//! What a terminal does with a frame, and when its size, font or graphics card changes.
//!
//! Follows `WebglRenderer.ts`, `RenderService.ts`, `CompositionHelper.ts` and `DevicePixelObserver.ts` of
//! xterm.js.
//! Copyright (c) 2016, 2018 The xterm.js authors. MIT License.

use js_sys::Array;
use wasm_bindgen::prelude::*;
use web_sys::{
    HtmlCanvasElement, IntersectionObserver, IntersectionObserverEntry, ResizeObserver,
    ResizeObserverBoxOptions, ResizeObserverEntry, ResizeObserverOptions, ResizeObserverSize,
};

use super::Error;
use super::elements::{NO_BAR, pixels, set_style};
use super::flat::{FlatCanvas, new_canvas};
use super::gl::GlCanvas;
use super::listen::{Listener, Order};
use super::terminal::{
    Clock, Event, Fault, Inner, Painter, RESTORE_WAIT, Shown, Surface, Watch, atlas_for, measure,
    size_of_cell, style,
};
use super::timers::timers_of;
use crate::draw::atlas::Glyphs;
use crate::draw::scene::Setting;
use crate::model::Dirty;
use crate::model::color_code::ColorRequest;

/// How long the cursor stands still before the text box comes after it, in milliseconds.
const REST: i32 = 100;

#[wasm_bindgen]
extern "C" {
    /// A `ResizeObserver`. The call of `web-sys` cannot tell that the browser refuses.
    type Sizes;

    #[wasm_bindgen(method, catch)]
    fn observe(
        this: &Sizes,
        canvas: &HtmlCanvasElement,
        options: &ResizeObserverOptions,
    ) -> Result<(), JsValue>;
}

impl Inner {
    pub(super) fn ask_frame(&self) {
        if self.is_closed.get() || self.asked_frame.get().is_some() {
            return;
        }
        let asked = self.on_frame.get().and_then(|run| {
            timers_of(&self.window)
                .request_animation_frame(run.as_ref().unchecked_ref())
                .ok()
        });
        self.asked_frame.set(asked);
    }

    pub(super) fn frame(&self) {
        self.asked_frame.set(None);
        if self.glides.take() {
            self.act(|view| view.glide(js_sys::Date::now()));
        }
        let mut rows = self.view.borrow_mut().frame();
        self.follow_effects();
        let is_held_back = self.view.borrow().is_held_back();
        if !self.is_hidden.get() && !is_held_back && self.draws_cursor.take() {
            let y = self.cursor().1;
            let rows = rows.get_or_insert(Dirty { first: y, last: y });
            rows.first = rows.first.min(y);
            rows.last = rows.last.max(y);
        }
        if let Some(rows) = rows {
            self.draw(rows);
        }
        self.follow_with_text_box();
        self.place_composition();
    }

    fn draw(&self, rows: Dirty) {
        let is_ready = match &mut self.painter.borrow_mut().surface {
            Surface::Gl(surface) => surface.is_ready(),
            Surface::Flat(_) => Ok(true),
        };
        // It is told once nothing of the terminal is borrowed any more, because the owner may call it.
        match is_ready {
            Ok(true) => {
                if let Some(fault) = self.draw_rows(rows) {
                    self.tell(Event::Fault(fault));
                }
            }
            // The next frame asks again.
            Ok(false) => self.act(crate::view::View::redraw),
            Err(_) => self.lose_webgl(),
        }
    }

    fn draw_rows(&self, rows: Dirty) -> Option<Fault> {
        let view = self.view.borrow();
        let options = self.options.borrow();
        let mut painter = self.painter.borrow_mut();
        let Painter {
            surface,
            scene,
            atlas,
            colors,
            size,
            ..
        } = &mut *painter;
        if !size.is_known() {
            return None;
        }
        let mut atlas = atlas.borrow_mut();
        let setting = Setting {
            size,
            colors,
            line_width: atlas.style().line_width(),
            unfocused_cursor: options.unfocused_cursor,
            is_cursor_on: self.blink.borrow().is_on(),
            find: options.find_colors,
        };
        self.has_drawn.set(true);
        scene.update(&view, rows, &setting, &mut *atlas);
        let layout = atlas.layout();
        match surface {
            Surface::Gl(surface) => {
                let is_whole = surface.draw(scene, &setting, atlas.pages(), layout);
                (!is_whole).then_some(Fault::GlyphsRefused)
            }
            // The next frame tries again.
            Surface::Flat(surface) => {
                let drawn = surface.draw(scene, &setting, atlas.pages(), layout);
                drawn.is_err().then_some(Fault::FrameNotDrawn)
            }
        }
    }

    fn draw_all(&self) {
        let last = self.cells().1 as i32 - 1;
        self.draw(Dirty { first: 0, last });
    }

    /// Makes the elements as large as the cells, and tells the view how large those are.
    pub(super) fn show_size(&self) {
        let (columns, rows) = self.cells();
        let size = {
            let mut painter = self.painter.borrow_mut();
            let size = painter.size;
            let (width, height) = size.on_page(columns, rows);
            let (width, height) = (pixels(width), pixels(height));
            let canvas = painter.surface.canvas();
            let style = [("width", width.as_str()), ("height", height.as_str())];
            set_style(canvas, &style);
            set_style(&self.elements.screen, &style);
            let (width, height) = (
                columns as u32 * size.cell_width,
                rows as u32 * size.cell_height,
            );
            // Setting a canvas's size empties it, also when it stays the same.
            if (canvas.width(), canvas.height()) != (width, height) {
                canvas.set_width(width);
                canvas.set_height(height);
            }
            if let Surface::Gl(surface) = &mut painter.surface {
                surface.resize(width, height);
            }
            painter.scene.clear();
            size
        };
        if size.is_known() {
            let (width, height) = size.cell_on_page();
            set_style(
                &self.elements.bar,
                &[("height", &pixels(rows as f64 * height))],
            );
            self.act(|view| view.set_cell_size(width, height));
        }
    }

    /// Measures the font. An answer the browser cannot give leaves the last one.
    pub(super) fn measure(&self) {
        let measured = measure(&self.document, &self.options.borrow());
        if let Some(character) = measured {
            self.painter.borrow_mut().character = character;
        }
    }

    /// Takes a new font, size, color or pixel ratio in.
    pub(super) fn restyle(&self) -> Result<(), Error> {
        let ratio = self.window.device_pixel_ratio();
        {
            let options = self.options.borrow();
            let mut painter = self.painter.borrow_mut();
            painter.size = size_of_cell(&options, painter.character, ratio);
            let style = style(&options, painter.size, &painter.colors);
            if *painter.atlas.borrow().style() != style {
                painter.atlas = atlas_for(&self.document, style)?;
                painter.surface.forget();
            }
        }
        self.show_size();
        self.act(crate::view::View::redraw);
        self.moves_text_box.set(true);
        Ok(())
    }

    /// Takes a change in that nobody asked for by a call. Without a window there is nothing to draw, and that
    /// is no fault.
    fn restyle_by_itself(&self) {
        if self.restyle().is_err() && self.document.default_view().is_some() {
            self.tell(Event::Fault(Fault::NotRestyled));
        }
    }

    pub(super) fn change_colors(&self, requests: &[ColorRequest]) {
        let (replies, changed) = {
            let options = self.options.borrow();
            let mut painter = self.painter.borrow_mut();
            let before = painter.colors.clone();
            let replies = painter.colors.apply(&options.theme, requests);
            (
                replies,
                (painter.colors != before).then(|| painter.colors.clone()),
            )
        };
        if let Some(colors) = changed {
            self.elements.set_colors(&colors);
            self.restyle_by_itself();
        }
        for reply in replies {
            self.tell(Event::Send(reply));
        }
    }

    // The graphics card

    pub(super) fn use_webgl(&self, is_wanted: bool) -> Result<(), Error> {
        if self.is_closed.get() {
            return Ok(());
        }
        let canvas = new_canvas(&self.document, 1, 1)?;
        let surface = if is_wanted {
            let mut surface = GlCanvas::new(canvas)?;
            // A terminal that shows something would be empty until the programs are linked. A new one shows nothing
            // yet, and its owner goes on meanwhile.
            if self.has_drawn.get() {
                surface.finish()?;
            }
            Surface::Gl(surface)
        } else {
            Surface::Flat(FlatCanvas::new(&self.document)?)
        };
        let mut listeners = Vec::new();
        if is_wanted {
            let inner = self.itself.clone();
            listeners.push(Listener::new(
                surface.canvas(),
                "webglcontextlost",
                Order::Usual,
                move |event: &web_sys::Event| {
                    // Without this the browser never gives the memory back.
                    event.prevent_default();
                    if let Some(inner) = inner.upgrade() {
                        inner.start(Clock::Restore, RESTORE_WAIT, false);
                    }
                },
            ));
            let inner = self.itself.clone();
            listeners.push(Listener::new(
                surface.canvas(),
                "webglcontextrestored",
                Order::Usual,
                move |_: &web_sys::Event| {
                    if let Some(inner) = inner.upgrade() {
                        inner.stop(&Clock::Restore);
                        inner.rebuild_webgl();
                    }
                },
            ));
        }
        self.stop(&Clock::Restore);
        *self.gl_listeners.borrow_mut() = listeners;
        self.elements.screen.append_child(surface.canvas())?;
        let old = std::mem::replace(&mut self.painter.borrow_mut().surface, surface);
        old.remove();
        self.show_size();
        self.follow_canvas();
        self.renew_blink();
        self.act(crate::view::View::redraw);
        Ok(())
    }

    /// The graphics card is back, with nothing left of what was on it.
    fn rebuild_webgl(&self) {
        let canvas = self.painter.borrow().surface.canvas().clone();
        let made = GlCanvas::new(canvas).and_then(|mut surface| {
            surface.finish()?;
            Ok(surface)
        });
        match made {
            Ok(surface) => {
                self.painter.borrow_mut().surface = Surface::Gl(surface);
                self.show_size();
                self.act(crate::view::View::redraw);
            }
            Err(_) => self.lose_webgl(),
        }
    }

    pub(super) fn lose_webgl(&self) {
        // A 2D canvas needs only memory. Without it the terminal keeps its last picture.
        if self.use_webgl(false).is_err() {
            self.tell(Event::Fault(Fault::NoCanvasLeft));
        }
        self.tell(Event::WebglLost);
    }

    // What the browser tells about the elements

    /// Notices when the window moves to a screen with other pixels, or the page is zoomed.
    pub(super) fn follow_ratio(&self) {
        let ratio = self.window.device_pixel_ratio();
        let query = format!("screen and (resolution: {ratio}dppx)");
        let list = self.window.match_media(&query).ok().flatten();
        let mut listeners = Vec::from_iter(list.map(|list| {
            let inner = self.itself.clone();
            Listener::new(&list, "change", Order::Usual, move |_: &web_sys::Event| {
                if let Some(inner) = inner.upgrade() {
                    inner.take_ratio();
                }
            })
        }));
        // Not every change of the ratio reaches the query, but each one resizes the window.
        let inner = self.itself.clone();
        listeners.push(Listener::new(
            &self.window,
            "resize",
            Order::Usual,
            move |_: &web_sys::Event| {
                if let Some(inner) = inner.upgrade()
                    && inner.window.device_pixel_ratio().to_bits() != ratio.to_bits()
                {
                    inner.take_ratio();
                }
            },
        ));
        // The old ones go last, because one of them can be running now.
        let _old = self.ratio_listeners.replace(listeners);
    }

    fn take_ratio(&self) {
        self.measure();
        self.restyle_by_itself();
        self.follow_ratio();
    }

    pub(super) fn watch(&self) -> Result<(), Error> {
        let inner = self.itself.clone();
        let on_seen = Closure::<dyn FnMut(Array)>::new(move |entries: Array| {
            let entry = entries.get(entries.length().wrapping_sub(1));
            if let (Some(inner), Some(entry)) = (
                inner.upgrade(),
                entry.dyn_ref::<IntersectionObserverEntry>(),
            ) {
                inner.set_hidden(!entry.is_intersecting());
            }
        });
        let seen = IntersectionObserver::new(on_seen.as_ref().unchecked_ref())?;
        seen.observe(&self.elements.screen);

        let inner = self.itself.clone();
        let on_sized = Closure::<dyn FnMut(Array)>::new(move |entries: Array| {
            let entry = entries.get(0);
            if let (Some(inner), Some(entry)) =
                (inner.upgrade(), entry.dyn_ref::<ResizeObserverEntry>())
            {
                inner.take_canvas_size(entry);
            }
        });
        let sized = ResizeObserver::new(on_sized.as_ref().unchecked_ref())?;
        *self.watch.borrow_mut() = Some(Watch {
            seen,
            sized,
            _on_seen: on_seen,
            _on_sized: on_sized,
        });
        self.follow_canvas();
        Ok(())
    }

    fn follow_canvas(&self) {
        let watch = self.watch.borrow();
        let Some(watch) = &*watch else { return };
        watch.sized.disconnect();
        let options = ResizeObserverOptions::new();
        options.set_box(ResizeObserverBoxOptions::DevicePixelContentBox);
        // A browser that cannot count a canvas's real pixels refuses, and the computed size stays.
        watch
            .sized
            .unchecked_ref::<Sizes>()
            .observe(self.painter.borrow().surface.canvas(), &options)
            .ok();
    }

    /// The canvas can be a pixel larger or smaller on the screen than computed, when the page starts it
    /// between two pixels. With its real size the text stays sharp.
    fn take_canvas_size(&self, entry: &ResizeObserverEntry) {
        // It is there, because this box is the one that was asked for.
        let sizes = entry.device_pixel_content_box_size();
        let size: ResizeObserverSize = sizes.get(0).unchecked_into();
        let (width, height) = (size.inline_size() as u32, size.block_size() as u32);
        if width == 0 || height == 0 {
            return;
        }
        {
            let painter = self.painter.borrow();
            let canvas = painter.surface.canvas();
            if (canvas.width(), canvas.height()) == (width, height) {
                return;
            }
            canvas.set_width(width);
            canvas.set_height(height);
        }
        // The canvas is empty now, and the browser shows it right after this. As in xterm, it stays empty
        // until the program lets its frame go.
        if self.view.borrow().is_held_back() {
            self.act(crate::view::View::redraw);
        } else {
            self.draw_all();
        }
    }

    fn set_hidden(&self, is_hidden: bool) {
        self.is_hidden.set(is_hidden);
        let is_measured = self.painter.borrow().size.is_known();
        if !is_hidden && !is_measured {
            self.measure();
            self.restyle_by_itself();
        }
        self.act(|view| view.set_hidden(is_hidden));
    }

    // The elements beside the canvas

    /// Shows the scrollbar and the mouse pointer as the view has them.
    pub(super) fn show_state(&self) {
        let (now, is_dragged) = {
            let view = self.view.borrow();
            let shown = Shown {
                bar: view.scrollbar(),
                is_mouse_read: view.is_mouse_read(),
                is_box_cursor: view.is_box_cursor(),
            };
            (shown, view.is_bar_dragged())
        };
        let before = self.shown.replace(now);
        let elements = &self.elements;
        if before.bar != now.bar {
            let bar = now.bar;
            set_style(
                &elements.slider,
                &[("top", &pixels(bar.top)), ("height", &pixels(bar.height))],
            );
            elements
                .bar
                .set_class_name(match (bar.is_shown, bar.fades) {
                    (true, _) => "xterm-visible xterm-scrollbar xterm-vertical",
                    (false, true) => "xterm-invisible xterm-scrollbar xterm-vertical xterm-fade",
                    (false, false) => NO_BAR,
                });
        }
        // Only a bad class name makes these fail.
        let toggle = |element: &web_sys::HtmlElement, name: &str, is_on: bool| {
            element.class_list().toggle_with_force(name, is_on).ok();
        };
        if self.shows_drag.replace(is_dragged) != is_dragged {
            toggle(&elements.slider, "xterm-active", is_dragged);
        }
        if before.is_mouse_read != now.is_mouse_read {
            toggle(&elements.root, "enable-mouse-events", now.is_mouse_read);
        }
        if before.is_box_cursor != now.is_box_cursor {
            toggle(&elements.root, "column-select", now.is_box_cursor);
        }
    }

    /// The cursor's cell in CSS pixels, from the screen's corner: left, top, width and height. None when it
    /// is scrolled out of view.
    fn cursor_place(&self) -> Option<(f64, f64, f64, f64)> {
        let (width, height) = self.painter.borrow().size.cell_on_page();
        let view = self.view.borrow();
        let buffer = view.content().buffer();
        if !buffer.is_cursor_in_view() {
            return None;
        }
        let column = buffer.x.min(view.content().columns() as i32 - 1);
        let line = buffer.line_at(buffer.base + buffer.y)?;
        let cells = f64::from(line.width(column as usize));
        Some((
            f64::from(column) * width,
            f64::from(buffer.y) * height,
            cells * width,
            height,
        ))
    }

    /// Moves the hidden text box to the cursor once that stands still. The original moves it in each frame. Each move of
    /// a box with the keyboard has the browser build all layers of the page again, 2 ms in every frame of a busy
    /// terminal. Only an input method asks where the box is, and [`Self::place_text_box`] runs before one starts.
    ///
    /// One that a right click has put above the screen goes back at once, as in the original, or it would take the
    /// clicks there for as long as the cursor moves.
    fn follow_with_text_box(&self) {
        if self.moves_text_box.get() && self.is_text_box_at_mouse.get() {
            self.place_text_box();
            if !self.is_text_box_at_mouse.get() {
                self.moves_text_box.set(false);
                return;
            }
        }
        if self.moves_text_box.get() && self.rests_at.get().is_none() {
            self.rests_at.set(Some(self.cursor()));
            self.start(Clock::Rest, REST, false);
        }
    }

    /// The cursor had its time to stand still.
    pub(super) fn end_rest(&self) {
        let did_rest = self.rests_at.take() == Some(self.cursor());
        if did_rest && self.moves_text_box.take() {
            self.place_text_box();
        }
        self.follow_with_text_box();
    }

    /// Keeps the hidden text box at the cursor, so an input method opens its window there.
    pub(super) fn place_text_box(&self) {
        if self.view.borrow().composing().is_some() {
            return;
        }
        let Some((left, top, width, height)) = self.cursor_place() else {
            return;
        };
        let height = pixels(height);
        set_style(
            &self.elements.text_box,
            &[
                ("left", &pixels(left)),
                ("top", &pixels(top)),
                ("width", &pixels(width)),
                ("height", &height),
                ("line-height", &height),
                ("z-index", "-5"),
            ],
        );
        self.is_text_box_at_mouse.set(false);
    }

    /// Shows the text an input method has not finished at the cursor, and the text box with it.
    pub(super) fn place_composition(&self) {
        if self.view.borrow().composing().is_none() {
            return;
        }
        let Some((left, top, _, height)) = self.cursor_place() else {
            return;
        };
        let (columns, _) = self.cells();
        let (cell_width, _) = self.painter.borrow().size.cell_on_page();
        let (left_text, top_text, height_text) = (pixels(left), pixels(top), pixels(height));
        let element = &self.elements.composition;
        {
            let options = self.options.borrow();
            set_style(
                element,
                &[
                    ("left", &left_text),
                    ("top", &top_text),
                    ("height", &height_text),
                    ("line-height", &height_text),
                    ("font-family", &options.font_family),
                    ("font-size", &pixels(options.font_size)),
                    ("max-width", &pixels(columns as f64 * cell_width - left)),
                    ("overflow", "hidden"),
                    ("direction", "rtl"),
                ],
            );
        }
        let bounds = element.get_bounding_client_rect();
        set_style(
            &self.elements.text_box,
            &[
                ("left", &left_text),
                ("top", &top_text),
                // Some input methods need a box of at least one pixel.
                ("width", &pixels(bounds.width().max(1.0))),
                ("height", &pixels(bounds.height().max(1.0))),
                ("line-height", &pixels(bounds.height())),
            ],
        );
    }

    pub(super) fn close(&self) {
        if self.is_closed.replace(true) {
            return;
        }
        self.listeners.borrow_mut().clear();
        self.drag_listeners.borrow_mut().clear();
        self.gl_listeners.borrow_mut().clear();
        self.ratio_listeners.borrow_mut().clear();
        if let Some(watch) = self.watch.borrow_mut().take() {
            watch.seen.disconnect();
            watch.sized.disconnect();
        }
        self.stop_all();
        if let Some(asked) = self.asked_frame.take() {
            timers_of(&self.window).cancel_animation_frame(asked);
        }
        self.drop_waiting();
        self.elements.root.remove();
        // A 2D canvas of one pixel takes the place, so the graphics card's memory is free at once.
        if let Ok(flat) = FlatCanvas::new(&self.document) {
            let old =
                std::mem::replace(&mut self.painter.borrow_mut().surface, Surface::Flat(flat));
            old.remove();
        }
    }
}

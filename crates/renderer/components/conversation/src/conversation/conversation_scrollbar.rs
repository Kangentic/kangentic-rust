//! The scrollbar over the whole conversation, loaded or not: `ConversationScrollbar.tsx`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::page::{
    ElementRef, Frame, Listener, SizeWatch, Timeout, scroll_offset, use_element_ref, window,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::ARROW_DOWN;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_virtual_list::rows_while_scrolling::SCROLL_RESTS_AFTER_MS;
use web_sys::Element as WebElement;

use super::conversation_skeleton::ConversationSkeleton;
use super::conversation_view::LogicalScroll;
use super::display_rows::DisplayRows;
use super::entry::EntryParts;
use super::scrollbar_math::{
    BOTTOM_EPSILON_PX, ScrollGeometry, ScrollbarLook, ThumbGeometry, compute_thumb_geometry,
    is_scrolled_to_bottom, shows_rail, thumb_position_to_offset,
};
use crate::page::{capture_pointer, client_y_of, px, set_scroll_top};

/// How a drag into history that is not loaded ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FarSeekOutcome {
    Landed,
    Failed,
    /// A newer drag took its place.
    Dropped,
}

/// The place of the thumb in the whole transcript while it is dragged, or held there after.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LogicalDrag {
    logical: f64,
    /// Whether that place is not loaded.
    is_far: bool,
    viewport_logical: f64,
}

impl LogicalDrag {
    fn is_far_at(self, logical: f64) -> bool {
        self.is_far && Some(self.logical) == Some(logical)
    }
}

/// A drag that rests this long in history that is not loaded asks for it.
const FAR_REST_MS: i32 = 120;
const FAR_RETRY_MS: i32 = 1000;

const RAIL_WIDTH_PX: f64 = 14.0;
const THUMB_MARGIN_PX: f64 = 3.0;
pub const ROW_LEFT_INSET_PX: f64 = 12.0;
/// Leaves the thumb as far from the turns as they are from the left edge.
pub const CONTENT_RIGHT_CLEARANCE_PX: f64 = (RAIL_WIDTH_PX - THUMB_MARGIN_PX) + ROW_LEFT_INSET_PX;

/// A pointer that is down on the rail.
#[derive(Debug, Clone, Copy)]
struct Press {
    pointer_id: i32,
    start_client_y: f64,
    start_thumb_top: f64,
    viewport_logical: f64,
}

/// What the scrollbar keeps between two drawings without drawing it.
#[derive(Default)]
struct Dragging {
    press: Cell<Option<Press>>,
    /// As the state of the same name, and right at once.
    drag_logical: Cell<Option<LogicalDrag>>,
    scroll_read: RefCell<Option<Frame>>,
    /// As the page said last. A drawing takes it from here.
    read: Cell<Option<ScrollGeometry>>,
    drawn: Cell<Option<ScrollbarLook>>,
    /// Draws the thumb at its exact place when the scroll rests, as the list does with its rows.
    rest: RefCell<Option<Timeout>>,
    drag_apply: RefCell<Option<Frame>>,
    pending_offset: Cell<Option<f64>>,
    rest_timer: RefCell<Option<Timeout>>,
    /// Each lets go of the thumb a while after its history came.
    let_go: RefCell<Vec<Timeout>>,
    asked_far: Cell<Option<f64>>,
    retried_far: Cell<Option<f64>>,
    logical: RefCell<Option<LogicalScroll>>,
}

/// The parts that ask for history that is not loaded.
#[derive(Clone)]
struct FarSeek {
    dragging: Rc<Dragging>,
    held_far: Signal<Option<LogicalDrag>>,
}

impl FarSeek {
    fn clear_rest_timer(&self) {
        self.dragging.rest_timer.take();
    }

    /// Calls `run` once the thumb rests. Each call takes the place of the one before.
    fn after_rest(&self, delay_ms: i32, asked: f64) {
        let seek = self.clone();
        let timer = Timeout::new(delay_ms, move || {
            seek.dragging.rest_timer.take();
            seek.ask(Some(asked));
        });
        drop(self.dragging.rest_timer.replace(timer));
    }

    fn ask(&self, asked: Option<f64>) {
        let dragging = &self.dragging;
        if dragging.asked_far.get() == asked {
            return;
        }
        dragging.asked_far.set(asked);
        let logical = dragging.logical.borrow().clone();
        let Some(answer) = logical.map(|logical| logical.far_seek(asked)) else {
            return;
        };
        let Some(asked) = asked else {
            return;
        };
        let seek = self.clone();
        spawn(async move {
            let outcome = answer.await;
            seek.answered(asked, outcome);
        });
    }

    fn answered(&self, asked: f64, outcome: FarSeekOutcome) {
        let dragging = &self.dragging;
        if dragging.asked_far.get() != Some(asked) {
            return;
        }
        dragging.asked_far.set(None);
        if outcome == FarSeekOutcome::Dropped {
            return;
        }
        if dragging.press.get().is_some() {
            let is_there = dragging
                .drag_logical
                .get()
                .is_some_and(|drag| drag.is_far_at(asked));
            if outcome == FarSeekOutcome::Failed
                && is_there
                && dragging.retried_far.get() != Some(asked)
            {
                dragging.retried_far.set(Some(asked));
                self.after_rest(FAR_RETRY_MS, asked);
            }
            return;
        }
        let mut held_far = self.held_far;
        let mut let_go = move || {
            let is_held = held_far
                .peek()
                .is_some_and(|held| Some(held.logical) == Some(asked));
            if is_held {
                held_far.set(None);
            }
        };
        if outcome == FarSeekOutcome::Failed {
            let_go();
        } else if let Some(timer) = Timeout::new(FAR_RETRY_MS, let_go) {
            dragging.let_go.borrow_mut().push(timer);
        }
    }
}

impl Dragging {
    /// Whether the page would look the same with the thumb where this geometry puts it. In this web view a frame
    /// that changes anything costs the one after it, and in a long conversation most turns of the wheel move the
    /// thumb by a part of a pixel.
    fn looks_as_drawn(&self, geometry: ScrollGeometry, rail: &ElementRef) -> bool {
        let Some((drawn, rail)) = self.drawn.get().zip(rail.get()) else {
            return false;
        };
        if self.press.get().is_some() {
            return false;
        }
        let next = ScrollbarLook {
            geometry,
            thumb: thumb_at(geometry, self.logical.borrow().as_ref(), None).0,
        };
        let ratio = window().map_or(1.0, |window| window.device_pixel_ratio());
        next.is_painted_as(&drawn, rail.get_bounding_client_rect().top(), ratio)
    }
}

/// The thumb, and how much of the whole transcript the view shows. A drag into history that is not loaded holds
/// the thumb where it is.
fn thumb_at(
    geometry: ScrollGeometry,
    logical: Option<&LogicalScroll>,
    far_drag: Option<LogicalDrag>,
) -> (ThumbGeometry, f64) {
    let ScrollGeometry {
        scroll_top,
        scroll_height,
        client_height: rail_size,
    } = geometry;
    let Some(logical) = logical else {
        let thumb = compute_thumb_geometry(scroll_top, scroll_height, rail_size, rail_size);
        return (thumb, 0.0);
    };
    let logical_top = logical.at_offset(scroll_top);
    let viewport_logical = (logical.at_offset(scroll_top + rail_size) - logical_top).max(1.0);
    let thumb = compute_thumb_geometry(
        far_drag.map_or(logical_top, |drag| drag.logical),
        logical.total(),
        far_drag.map_or(viewport_logical, |drag| drag.viewport_logical),
        rail_size,
    );
    (thumb, viewport_logical)
}

fn geometry_of(container: &WebElement) -> ScrollGeometry {
    ScrollGeometry {
        scroll_top: scroll_offset(container, "scrollTop"),
        scroll_height: f64::from(container.scroll_height()),
        client_height: f64::from(container.client_height()),
    }
}

#[component]
pub fn ConversationScrollbar(
    container: ElementRef,
    rows: DisplayRows,
    onjumptolatest: Callback<()>,
    onshowrailchange: Option<Callback<bool>>,
    /// The scale of the whole transcript. Without it the rail stands for what is loaded, which is all.
    logical: Option<LogicalScroll>,
    #[props(default = true)] window_reaches_tail: bool,
    /// Counts the drawings of the list. A row that was measured changes what [`LogicalScroll`] says, and the
    /// original draws this again with each drawing of the list.
    drawing: u32,
) -> Element {
    let _ = drawing;
    // `None` until the page was asked. The original draws that as a container of no height.
    let mut read_geometry = use_signal(|| None::<ScrollGeometry>);
    let mut is_dragging = use_signal(|| false);
    let mut is_hovering_rail = use_signal(|| false);
    let mut drag_logical = use_signal(|| None::<LogicalDrag>);
    let mut held_far = use_signal(|| None::<LogicalDrag>);
    let dragging = use_hook(Rc::<Dragging>::default);
    let rail = use_element_ref();
    dragging.logical.replace(logical.clone());
    let seek = FarSeek {
        dragging: Rc::clone(&dragging),
        held_far,
    };
    // Its frames and timers hold it.
    use_drop({
        let dragging = Rc::clone(&dragging);
        move || {
            dragging.scroll_read.take();
            dragging.rest.take();
            dragging.drag_apply.take();
            dragging.rest_timer.take();
            dragging.let_go.take();
        }
    });

    use_effect_on(rows.len(), {
        let (container, dragging, rail) = (container.clone(), Rc::clone(&dragging), rail.clone());
        move |_| {
            let element = container.get()?;
            let mut read = {
                let (element, dragging) = (element.clone(), Rc::clone(&dragging));
                move || {
                    let next = geometry_of(&element);
                    dragging.read.set(Some(next));
                    dragging.rest.take();
                    // Writing the same draws again.
                    if dragging.drawn.get().map(|drawn| drawn.geometry) != Some(next) {
                        read_geometry.set(Some(next));
                    }
                }
            };
            read();
            let sizes = SizeWatch::new(read.clone());
            if let Some(sizes) = &sizes {
                sizes.watch(&element);
            }
            let scrolled = element.clone();
            let scroll = Listener::bubble(&element, "scroll", move |_| {
                if dragging.scroll_read.borrow().is_some() {
                    return;
                }
                let (mut read, waiting) = (read.clone(), Rc::clone(&dragging));
                let (element, rail) = (scrolled.clone(), rail.clone());
                let frame = Frame::new(move || {
                    waiting.scroll_read.take();
                    let next = geometry_of(&element);
                    if held_far.peek().is_none() && waiting.looks_as_drawn(next, &rail) {
                        waiting.read.set(Some(next));
                        drop(
                            waiting
                                .rest
                                .replace(Timeout::new(SCROLL_RESTS_AFTER_MS, read)),
                        );
                    } else {
                        read();
                    }
                });
                dragging.scroll_read.replace(frame);
            });
            Some((scroll, sizes))
        }
    });

    let was_read = read_geometry().is_some();
    let geometry = dragging.read.get().unwrap_or_default();
    let ScrollGeometry {
        scroll_top,
        scroll_height,
        client_height: rail_size,
    } = geometry;
    let far_drag = drag_logical()
        .filter(|drag| drag.is_far)
        .or(held_far())
        .filter(|_| logical.is_some());
    let (thumb, _) = thumb_at(geometry, logical.as_ref(), far_drag);
    let ThumbGeometry {
        thumb_top,
        thumb_size,
    } = thumb;
    let look = ScrollbarLook { geometry, thumb };
    dragging.drawn.set(was_read.then_some(look));

    let flush_drag_offset = {
        let (container, dragging) = (container.clone(), Rc::clone(&dragging));
        use_callback(move |()| {
            dragging.drag_apply.take();
            if let Some((container, offset)) = container.get().zip(dragging.pending_offset.get()) {
                set_scroll_top(&container, offset);
            }
        })
    };
    let handle_pointer_down = {
        let (dragging, rail, logical) = (Rc::clone(&dragging), rail.clone(), logical.clone());
        move |event: PointerEvent| {
            event.prevent_default();
            // The thumb may have been drawn a part of a pixel ago.
            let geometry = dragging.read.get().unwrap_or_default();
            let (thumb, viewport_logical) = thumb_at(geometry, logical.as_ref(), far_drag);
            // The original throws here for a pointer that is gone, so nothing is dragged.
            let rail = rail.get();
            if !rail.is_some_and(|rail| capture_pointer(&rail, event.pointer_id())) {
                return;
            }
            dragging.retried_far.set(None);
            dragging.press.set(Some(Press {
                pointer_id: event.pointer_id(),
                start_client_y: client_y_of(&event),
                start_thumb_top: thumb.thumb_top,
                viewport_logical: far_drag.map_or(viewport_logical, |held| held.viewport_logical),
            }));
            if far_drag.is_some() {
                dragging.drag_logical.set(far_drag);
                drag_logical.set(far_drag);
                held_far.set(None);
            }
            is_dragging.set(true);
        }
    };
    let handle_pointer_move = {
        let (dragging, logical, seek) = (Rc::clone(&dragging), logical.clone(), seek.clone());
        move |event: PointerEvent| {
            let press = dragging
                .press
                .get()
                .filter(|press| press.pointer_id == event.pointer_id());
            let Some(press) = press else {
                return;
            };
            let thumb = ThumbGeometry {
                thumb_top: press.start_thumb_top + (client_y_of(&event) - press.start_client_y),
                thumb_size,
            };
            let offset = if let Some(logical) = &logical {
                let target = thumb_position_to_offset(
                    thumb,
                    logical.total(),
                    press.viewport_logical,
                    rail_size,
                );
                let offset = logical.offset_at(target);
                let drag = LogicalDrag {
                    logical: target,
                    is_far: offset.is_none(),
                    viewport_logical: press.viewport_logical,
                };
                dragging.drag_logical.set(Some(drag));
                drag_logical.set(Some(drag));
                seek.clear_rest_timer();
                if drag.is_far {
                    seek.after_rest(FAR_REST_MS, target);
                } else if dragging.asked_far.get().is_some() {
                    seek.ask(None);
                }
                offset
            } else {
                Some(thumb_position_to_offset(
                    thumb,
                    scroll_height,
                    rail_size,
                    rail_size,
                ))
            };
            dragging.pending_offset.set(offset);
            if offset.is_some() && dragging.drag_apply.borrow().is_none() {
                let frame = Frame::new(move || flush_drag_offset.call(()));
                dragging.drag_apply.replace(frame);
            }
        }
    };
    let handle_pointer_up = {
        let (dragging, seek) = (Rc::clone(&dragging), seek);
        let has_logical = logical.is_some();
        use_callback(move |event: PointerEvent| {
            let press = dragging.press.get();
            if press.is_none_or(|press| press.pointer_id != event.pointer_id()) {
                return;
            }
            dragging.press.set(None);
            is_dragging.set(false);
            seek.clear_rest_timer();
            let released = dragging.drag_logical.take();
            drag_logical.set(None);
            if let Some(released) = released.filter(|released| released.is_far && has_logical) {
                seek.ask(Some(released.logical));
                held_far.set(Some(released));
            }
            let waits = dragging.drag_apply.borrow().is_some();
            if waits {
                flush_drag_offset.call(());
            }
        })
    };

    // Once the history the thumb stands for is there, the list goes to it.
    use_effect_on((logical.clone(), held_far()), {
        let (container, dragging) = (container.clone(), Rc::clone(&dragging));
        move |(logical, held)| {
            let drag = dragging.drag_logical.get().filter(|drag| drag.is_far);
            let pending = drag.or(*held)?;
            let offset = logical.as_ref()?.offset_at(pending.logical)?;
            if let Some(container) = container.get() {
                set_scroll_top(&container, offset);
            }
            // The list draws and measures the rows there first.
            let frame = Rc::new(RefCell::new(None::<Frame>));
            let next = Rc::downgrade(&frame);
            let shows = move || {
                if dragging.press.get().is_none() {
                    held_far.set(None);
                } else if dragging
                    .drag_logical
                    .get()
                    .is_some_and(|drag| drag.is_far_at(pending.logical))
                {
                    let drag = LogicalDrag {
                        is_far: false,
                        ..pending
                    };
                    dragging.drag_logical.set(Some(drag));
                    drag_logical.set(Some(drag));
                }
            };
            let first = Frame::new(move || {
                if let Some(frame) = next.upgrade() {
                    let second = Frame::new(shows);
                    drop(frame.replace(second));
                }
            });
            frame.replace(first);
            Some(frame)
        }
    });

    let is_at_bottom = is_scrolled_to_bottom(geometry, BOTTOM_EPSILON_PX);
    let shows_rail = shows_rail(geometry, logical.is_some());
    let drag_label_ts = logical
        .as_ref()
        .zip(drag_logical())
        .and_then(|(logical, drag)| logical.time_at(drag.logical));
    // The view guesses it before this has asked the page, so it hears the first answer too when that is no.
    use_effect_on(was_read.then_some(shows_rail), move |shows_rail| {
        if let Some((changed, shows_rail)) = onshowrailchange.zip(*shows_rail) {
            changed.call(shows_rail);
        }
    });

    let progress = if scroll_height > rail_size {
        scroll_top / (scroll_height - rail_size)
    } else {
        0.0
    };
    let last = rows.len().saturating_sub(1);
    let anchored_index = (progress * last as f64).round().clamp(0.0, last as f64) as usize;
    let anchored_row = rows.get(anchored_index).filter(|_| logical.is_none());
    let shows_thumb_wide = is_dragging() || is_hovering_rail();
    let bubble_top = px(thumb_top.max(0.0));
    let is_far_from_end = look.is_far_from_end() || !window_reaches_tail;
    rsx! {
        if far_drag.is_some() {
            ConversationSkeleton {
                class: "absolute top-0 bottom-0 left-0",
                style: "right:{RAIL_WIDTH_PX}px",
            }
        }
        if shows_rail {
            div {
                onmounted: move |event| rail.keep(&event),
                class: if shows_thumb_wide {
                    "absolute top-0 bottom-0 right-0 select-none transition-colors duration-150 bg-fg/[0.05]"
                } else {
                    "absolute top-0 bottom-0 right-0 select-none transition-colors duration-150 bg-fg/[0.02]"
                },
                style: "width:{RAIL_WIDTH_PX}px",
                onmouseenter: move |_| is_hovering_rail.set(true),
                onmouseleave: move |_| is_hovering_rail.set(false),
                onpointerdown: handle_pointer_down,
                onpointermove: handle_pointer_move,
                onpointerup: move |event| handle_pointer_up.call(event),
                onpointercancel: move |event| handle_pointer_up.call(event),
                "data-testid": "conversation-scrollbar-rail",
                div {
                    class: if shows_thumb_wide {
                        "absolute w-2 rounded-sm transition-colors duration-150 bg-[var(--kng-edge-input)]"
                    } else {
                        "absolute w-2 rounded-sm transition-colors duration-150 bg-[var(--kng-edge)]"
                    },
                    style: "top:{px(thumb_top)};height:{px(thumb_size)};right:{THUMB_MARGIN_PX}px",
                    "data-testid": "conversation-scrollbar-thumb",
                }
                if let Some(label_ts) = drag_label_ts.filter(|_| is_dragging()) {
                    div {
                        class: "absolute right-full mr-2 whitespace-nowrap rounded-md border border-edge bg-surface-raised px-2 py-1.5 text-[11px] text-fg shadow-lg",
                        style: "top:{bubble_top}",
                        "data-testid": "conversation-scrollbar-bubble",
                        {LocalTime::now().format_month_day_time(label_ts)}
                    }
                }
                if let Some(row) = anchored_row.filter(|_| is_dragging()) {
                    div {
                        class: "absolute right-full mr-2 whitespace-nowrap rounded-md border border-edge bg-surface-raised px-2 py-1.5 text-[11px] text-fg shadow-lg flex flex-col gap-1",
                        style: "top:{bubble_top}",
                        "data-testid": "conversation-scrollbar-bubble",
                        if row.entry.ts() > 0.0 {
                            span { {LocalTime::now().format_time(row.entry.ts())} }
                        }
                        span { class: "text-fg-muted",
                            {t!("{position} of {total}", position = anchored_index + 1, total = rows.len())}
                        }
                    }
                }
            }
        }
        if (!is_at_bottom || !window_reaches_tail) && scroll_height > 0.0 {
            button {
                r#type: "button",
                onclick: move |_| onjumptolatest.call(()),
                class: "absolute bottom-3 left-1/2 -translate-x-1/2 flex items-center gap-1.5 rounded-full border border-edge bg-surface-raised px-3 py-1.5 text-xs text-fg-secondary shadow-lg hover:bg-surface-hover transition-colors",
                "data-testid": "conversation-jump-to-latest",
                "data-far": is_far_from_end.then_some("true"),
                Icon { icon: ARROW_DOWN, size: 13.0 }
                {t!("Jump to latest")}
            }
        }
    }
}

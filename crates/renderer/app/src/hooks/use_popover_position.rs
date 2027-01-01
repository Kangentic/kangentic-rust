//! Puts a popover beside its trigger, where the window has room for it.
//!
//! `ui-common` has the hook, and calls [`place_popover`] through its `Outside` each time a popover opens.

use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverPlacement, PopoverStrategy,
    PopoverVertical, PreferRight,
};
use kangentic_ui_common::page;
use wasm_bindgen::JsCast as _;
use web_sys::{Element, HtmlElement};

/// Between a popover and its trigger.
const POPOVER_GAP: f64 = 8.0;

/// The edges of the trigger in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TriggerEdges {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub width: f64,
}

/// A trigger, its popover and the window around them.
pub trait PopoverPage {
    fn trigger(&self) -> TriggerEdges;
    /// Width and height as the page lays it out. An animation that scales the popover changes nothing here.
    fn popover_size(&self) -> (f64, f64);
    fn window_size(&self) -> (f64, f64);
    /// The window without its scroll bars, which is what `right` and `bottom` count from.
    fn layout_size(&self) -> (f64, f64);
    /// Writes to the popover's own style. An empty value takes the property away.
    fn write(&self, name: &str, value: &str);
}

fn px(value: f64) -> String {
    // JavaScript writes minus zero without its sign.
    format!("{}px", value + 0.0)
}

/// Which side of the trigger a dropdown goes to, and the room there.
fn choose_dropdown(
    trigger: TriggerEdges,
    (width, height): (f64, f64),
    (window_width, window_height): (f64, f64),
    options: PopoverOptions,
) -> (PopoverPlacement, f64) {
    let padding = options.viewport_padding;
    let prefers_right = match options.prefer_right {
        PreferRight::Auto => trigger.left + trigger.width / 2.0 > window_width / 2.0,
        PreferRight::Yes => true,
        PreferRight::No => false,
    };
    let space_below = window_height - trigger.bottom - padding;
    let space_above = trigger.top - padding;
    let (fits_below, fits_above) = (height <= space_below, height <= space_above);
    let opens_above = match options.prefer_vertical {
        PopoverVertical::Above => fits_above || !fits_below,
        PopoverVertical::Below => !fits_below && (fits_above || space_above > space_below),
    };
    let aligns_right = if prefers_right {
        trigger.right - width >= padding
    } else {
        trigger.left + width + padding > window_width
    };
    let (vertical, space) = if opens_above {
        (PopoverVertical::Above, space_above)
    } else {
        (PopoverVertical::Below, space_below)
    };
    let horizontal = if aligns_right {
        PopoverHorizontal::Right
    } else {
        PopoverHorizontal::Left
    };
    (
        PopoverPlacement {
            vertical,
            horizontal,
        },
        space,
    )
}

fn place_dropdown(
    page: &dyn PopoverPage,
    trigger: TriggerEdges,
    options: PopoverOptions,
) -> PopoverPlacement {
    let window_size = page.window_size();
    let (placement, space) = choose_dropdown(trigger, page.popover_size(), window_size, options);
    let opens_above = placement.vertical == PopoverVertical::Above;
    let aligns_right = placement.horizontal == PopoverHorizontal::Right;
    if options.strategy == PopoverStrategy::Fixed {
        let (layout_width, layout_height) = page.layout_size();
        page.write("position", "fixed");
        page.write("margin-top", "");
        page.write("margin-bottom", "");
        // It hangs on the edge that faces the trigger, so what is added later grows away from it.
        if opens_above {
            page.write("top", "");
            page.write("bottom", &px(layout_height - trigger.top + POPOVER_GAP));
        } else {
            page.write("bottom", "");
            page.write("top", &px(trigger.bottom + POPOVER_GAP));
        }
        if aligns_right {
            page.write("left", "");
            page.write("right", &px(layout_width - trigger.right));
        } else {
            page.write("right", "");
            page.write("left", &px(trigger.left));
        }
        let available_width = if aligns_right {
            trigger.right - options.viewport_padding
        } else {
            window_size.0 - trigger.left - options.viewport_padding
        };
        let height = px((space - POPOVER_GAP).max(0.0));
        page.write("--popover-available-height", &height);
        page.write("--popover-available-width", &px(available_width.max(0.0)));
        return placement;
    }
    if opens_above {
        page.write("bottom", "100%");
        page.write("top", "");
        page.write("margin-bottom", "8px");
        page.write("margin-top", "");
    } else {
        page.write("top", "100%");
        page.write("bottom", "");
        page.write("margin-top", "8px");
        page.write("margin-bottom", "");
    }
    let (near, far) = if aligns_right {
        ("right", "left")
    } else {
        ("left", "right")
    };
    page.write(near, "0");
    page.write(far, "");
    placement
}

fn place_flyout(
    page: &dyn PopoverPage,
    trigger: TriggerEdges,
    options: PopoverOptions,
) -> PopoverPlacement {
    let padding = options.viewport_padding;
    let (width, height) = page.popover_size();
    let (window_width, window_height) = page.window_size();
    let fits_right = trigger.right + width + padding <= window_width;
    let fits_left = trigger.left - width >= padding;
    let has_more_room_left = trigger.left > window_width - trigger.right;
    let goes_left = !fits_right && (fits_left || has_more_room_left);
    let placement = PopoverPlacement {
        vertical: PopoverVertical::Below,
        horizontal: if goes_left {
            PopoverHorizontal::Left
        } else {
            PopoverHorizontal::Right
        },
    };
    if options.strategy == PopoverStrategy::Fixed {
        page.write("position", "fixed");
        page.write("margin-left", "");
        page.write("margin-right", "");
        // One pixel over its trigger, so the pointer crosses no gap on its way.
        if goes_left {
            page.write("left", "");
            page.write("right", &px(page.layout_size().0 - trigger.left - 1.0));
        } else {
            page.write("left", &px(trigger.right - 1.0));
            page.write("right", "");
        }
        let lowest_top = window_height - padding - height;
        page.write("top", &px(trigger.top.min(lowest_top).max(padding)));
        return placement;
    }
    if goes_left {
        page.write("right", "100%");
        page.write("left", "");
        page.write("margin-right", "-1px");
        page.write("margin-left", "");
    } else {
        page.write("left", "100%");
        page.write("right", "");
        page.write("margin-left", "-1px");
        page.write("margin-right", "");
    }
    page.write("top", "0");
    let overflow = trigger.top + height + padding - window_height;
    if overflow > 0.0 {
        page.write("top", &format!("-{overflow}px"));
    }
    placement
}

/// Measures and places the popover, and says which side it came out on.
pub fn place(page: &dyn PopoverPage, options: PopoverOptions) -> PopoverPlacement {
    let trigger = page.trigger();
    let placement = match options.mode {
        PopoverMode::Dropdown => {
            // Before its size is read. A list with no width yet is measured as one long line.
            let width = if options.match_trigger_width {
                px(trigger.width)
            } else {
                String::new()
            };
            page.write("width", &width);
            place_dropdown(page, trigger, options)
        }
        PopoverMode::Flyout => place_flyout(page, trigger, options),
    };
    page.write("visibility", "visible");
    placement
}

/// The real page.
struct BrowserPopover<'page> {
    trigger: &'page Element,
    popover: &'page HtmlElement,
}

impl PopoverPage for BrowserPopover<'_> {
    fn trigger(&self) -> TriggerEdges {
        let rect = self.trigger.get_bounding_client_rect();
        TriggerEdges {
            left: rect.left(),
            top: rect.top(),
            right: rect.right(),
            bottom: rect.bottom(),
            width: rect.width(),
        }
    }

    fn popover_size(&self) -> (f64, f64) {
        (
            self.popover.offset_width().into(),
            self.popover.offset_height().into(),
        )
    }

    fn window_size(&self) -> (f64, f64) {
        page::window_size()
    }

    fn layout_size(&self) -> (f64, f64) {
        let root = page::document().and_then(|document| document.document_element());
        root.map_or((0.0, 0.0), |root| {
            (root.client_width().into(), root.client_height().into())
        })
    }

    fn write(&self, name: &str, value: &str) {
        // Fails only for a style the browser owns, which an element's own is not.
        let _ = self.popover.style().set_property(name, value);
    }
}

/// `Outside::place_popover` of the app.
#[must_use]
pub fn place_popover(
    trigger: &Element,
    popover: &Element,
    options: PopoverOptions,
) -> PopoverPlacement {
    popover
        .dyn_ref()
        .map_or_else(PopoverPlacement::default, |popover| {
            place(&BrowserPopover { trigger, popover }, options)
        })
}

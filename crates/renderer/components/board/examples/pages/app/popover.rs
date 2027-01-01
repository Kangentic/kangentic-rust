//! `usePopoverPosition`, whose port is behind `Outside`. The example of `ui-common` has the same.

use kangentic_ui_common::overlays::popover_position::{
    PopoverHorizontal, PopoverMode, PopoverOptions, PopoverPlacement, PopoverStrategy,
    PopoverVertical, PreferRight,
};
use kangentic_ui_common::page;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

fn write_styles(element: &HtmlElement, styles: &[(&str, &str)]) {
    for (name, value) in styles {
        // Fails only for a name that is no property.
        let _ = element.style().set_property(name, value);
    }
}

/// Puts a popover beside its trigger.
pub fn place_popover(
    trigger: &web_sys::Element,
    popover: &web_sys::Element,
    options: PopoverOptions,
) -> PopoverPlacement {
    let (Some(popover), Some(document)) = (popover.dyn_ref::<HtmlElement>(), page::document())
    else {
        return PopoverPlacement::default();
    };
    let trigger = trigger.get_bounding_client_rect();
    let padding = options.viewport_padding;
    let (window_width, window_height) = page::window_size();
    let px = |value: f64| format!("{value}px");
    if options.mode == PopoverMode::Dropdown {
        let width = if options.match_trigger_width {
            px(trigger.width())
        } else {
            String::new()
        };
        write_styles(popover, &[("width", &width)]);
    }
    let width = f64::from(popover.offset_width());
    let height = f64::from(popover.offset_height());
    let mut vertical = PopoverVertical::Below;
    let horizontal;
    if options.mode == PopoverMode::Dropdown {
        let prefers_right = match options.prefer_right {
            PreferRight::Auto => trigger.left() + trigger.width() / 2.0 > window_width / 2.0,
            PreferRight::Yes => true,
            PreferRight::No => false,
        };
        let space_below = window_height - trigger.bottom() - padding;
        let space_above = trigger.top() - padding;
        let (fits_below, fits_above) = (height <= space_below, height <= space_above);
        let is_above = if options.prefer_vertical == PopoverVertical::Above {
            fits_above || !fits_below
        } else {
            !fits_below && (fits_above || space_above > space_below)
        };
        if is_above {
            vertical = PopoverVertical::Above;
        }
        let is_right = if prefers_right {
            trigger.right() - width >= padding
        } else {
            trigger.left() + width + padding > window_width
        };
        horizontal = if is_right {
            PopoverHorizontal::Right
        } else {
            PopoverHorizontal::Left
        };
        if options.strategy == PopoverStrategy::Fixed {
            let layout = document.document_element();
            let layout_size = |size: fn(&web_sys::Element) -> i32| layout.as_ref().map_or(0, size);
            let layout_width = f64::from(layout_size(web_sys::Element::client_width));
            let layout_height = f64::from(layout_size(web_sys::Element::client_height));
            let (top, bottom) = if is_above {
                (String::new(), px(layout_height - trigger.top() + 8.0))
            } else {
                (px(trigger.bottom() + 8.0), String::new())
            };
            let (left, right) = if is_right {
                (String::new(), px(layout_width - trigger.right()))
            } else {
                (px(trigger.left()), String::new())
            };
            let side = if is_above { space_above } else { space_below };
            let room = if is_right {
                trigger.right() - padding
            } else {
                window_width - trigger.left() - padding
            };
            write_styles(
                popover,
                &[
                    ("position", "fixed"),
                    ("margin-top", ""),
                    ("margin-bottom", ""),
                    ("top", &top),
                    ("bottom", &bottom),
                    ("left", &left),
                    ("right", &right),
                    ("--popover-available-height", &px((side - 8.0).max(0.0))),
                    ("--popover-available-width", &px(room.max(0.0))),
                ],
            );
        } else {
            let (top, bottom) = if is_above { ("", "100%") } else { ("100%", "") };
            let (left, right) = if is_right { ("", "0") } else { ("0", "") };
            let margin = |is_set: bool| if is_set { "8px" } else { "" };
            write_styles(
                popover,
                &[
                    ("top", top),
                    ("bottom", bottom),
                    ("margin-top", margin(!is_above)),
                    ("margin-bottom", margin(is_above)),
                    ("left", left),
                    ("right", right),
                ],
            );
        }
    } else {
        let fits_right = trigger.right() + width + padding <= window_width;
        let fits_left = trigger.left() - width >= padding;
        let is_right =
            fits_right || (!fits_left && trigger.left() <= window_width - trigger.right());
        horizontal = if is_right {
            PopoverHorizontal::Right
        } else {
            PopoverHorizontal::Left
        };
        let (near, far) = if is_right {
            (("left", "right"), ("margin-left", "margin-right"))
        } else {
            (("right", "left"), ("margin-right", "margin-left"))
        };
        let overflow = trigger.top() + height + padding - window_height;
        let top = if overflow > 0.0 {
            px(-overflow)
        } else {
            "0".to_owned()
        };
        write_styles(
            popover,
            &[
                (near.0, "100%"),
                (near.1, ""),
                (far.0, "-1px"),
                (far.1, ""),
                ("top", &top),
            ],
        );
    }
    write_styles(popover, &[("visibility", "visible")]);
    PopoverPlacement {
        vertical,
        horizontal,
    }
}

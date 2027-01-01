use std::cell::Cell;
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;

use crate::overlays::overlay_phase::{
    OverlayPhaseName, OverlayVariant, content_class, use_overlay_phase,
};
use crate::overlays::portal::Portal;
use crate::page::{ElementRef, use_element_ref};

/// What a popover remembers of being open.
#[derive(Default)]
struct Presence {
    was_open: Cell<bool>,
    is_closing: Cell<bool>,
    times_opened: Cell<u32>,
}

/// A popover that fades in and out. It stays in the page until it has faded.
///
/// Style it with single properties such as `max_height`, never with `style`. See
/// [`use_popover_position`](crate::overlays::popover_position::use_popover_position).
#[component]
pub fn OverlayPopover(
    open: bool,
    popover: Option<ElementRef>,
    #[props(default)] class: String,
    #[props(default = "top center".to_owned())] transform_origin: String,
    /// At the end of the page, where nothing clips it.
    #[props(default)]
    portal: bool,
    #[props(default)] skip_enter: bool,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let presence = use_hook(|| {
        Rc::new(Presence {
            was_open: Cell::new(open),
            ..Presence::default()
        })
    });
    let redraw = use_hook(schedule_update);
    if presence.was_open.replace(open) != open {
        presence.is_closing.set(!open);
        if open {
            presence.times_opened.set(presence.times_opened.get() + 1);
        }
    }
    if !open && !presence.is_closing.get() {
        return VNode::empty();
    }
    let times_opened = presence.times_opened.get();
    let onexited = move |()| {
        presence.is_closing.set(false);
        redraw();
    };
    rsx! {
        // A list of one, so that opening it while it fades away starts it over.
        for opening in [times_opened] {
            OverlayPopoverContent {
                key: "{opening}",
                closing: !open,
                onexited: onexited.clone(),
                popover: popover.clone(),
                class: class.clone(),
                transform_origin: transform_origin.clone(),
                portal,
                skip_enter,
                attributes: attributes.clone(),
                children: children.clone(),
            }
        }
    }
}

#[component]
fn OverlayPopoverContent(
    closing: bool,
    onexited: EventHandler<()>,
    popover: Option<ElementRef>,
    class: String,
    transform_origin: String,
    portal: bool,
    skip_enter: bool,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let own = use_element_ref();
    let phase = use_overlay_phase(OverlayVariant::Popover, skip_enter, move || {
        onexited.call(())
    });
    use_effect(use_reactive!(|closing| {
        if closing {
            phase.request_close();
        }
    }));
    // The phase follows in an effect, which is a drawing later. The press shows now.
    let content_class = if closing {
        content_class(OverlayVariant::Popover, OverlayPhaseName::Exiting)
    } else {
        phase.content_class()
    };
    let pointer_class = if closing { "pointer-events-none" } else { "" };
    let draw = move |portal: Vec<Attribute>| {
        let (own, popover, ended) = (own.clone(), popover.clone(), own.clone());
        rsx! {
            div {
                onmounted: move |event| {
                    own.keep(&event);
                    if let Some(popover) = &popover {
                        popover.keep(&event);
                    }
                },
                transform_origin: "{transform_origin}",
                class: "{class} {content_class} {pointer_class}",
                onanimationend: move |event| phase.animation_ended(&event, &ended),
                "data-dismissable-layer": "true",
                ..attributes.clone(),
                ..portal,
                {children.clone()}
            }
        }
    };
    if portal {
        rsx! {
            Portal { draw }
        }
    } else {
        draw(Vec::new())
    }
}

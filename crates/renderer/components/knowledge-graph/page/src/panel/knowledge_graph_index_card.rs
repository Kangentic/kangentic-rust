//! What the index holds, in a panel beside its card: `KnowledgeGraphIndexCard.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{KnowledgeGraphCoverageSummary, KnowledgeGraphIndexSummary};
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::page::{
    self, ElementRef, Listener, SizeWatch, use_document_capture, use_element_ref, use_escape,
    use_outside_press,
};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::DATABASE;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::settings_card::{CardSourceList, SettingsCard};
use kangentic_ui_stores_board::screen::use_effect_on;
use web_sys::Element as WebElement;
use web_sys::wasm_bindgen::JsCast;

use crate::panel::index_panel_lines::index_map_lines;
use crate::panel::panel_card::{CARD_CLASS, OpenSettingsButton, SectionHeader, SectionOpens};
use crate::panel::use_index_source_lines::use_index_source_lines;

/// Kept from the edges of the window where there is no column to stay in. The lower one leaves room for the status bar.
const FALLBACK_TOP: f64 = 8.0;
const FALLBACK_BOTTOM_PADDING: f64 = 40.0;
const MIN_HEIGHT: f64 = 160.0;

/// Where the panel may stand, from top to bottom: beside the column its card is in.
fn band_of(card: &WebElement) -> (f64, f64) {
    match card.closest("[data-graph-chrome=\"left\"]") {
        Ok(Some(column)) => {
            let bounds = column.get_bounding_client_rect();
            (bounds.top(), bounds.bottom())
        }
        _ => (
            FALLBACK_TOP,
            page::window_size().1 - FALLBACK_BOTTOM_PADDING,
        ),
    }
}

/// Whether the card is still to be seen in what scrolled.
fn is_seen_in(card: &WebElement, scrolled: &WebElement) -> bool {
    let (card, bounds) = (
        card.get_bounding_client_rect(),
        scrolled.get_bounding_client_rect(),
    );
    card.top() >= bounds.top() - 1.0 && card.bottom() <= bounds.bottom() + 1.0
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    left: f64,
    top: f64,
    max_height: f64,
}

/// Beside the card, lifted until all of it is in the band.
fn placement(card: &ElementRef, content: &ElementRef) -> Option<Placement> {
    let (card, content) = (card.get()?, content.get()?);
    let bounds = card.get_bounding_client_rect();
    let (top, bottom) = band_of(&card);
    let max_height = MIN_HEIGHT.max(bottom - top);
    let height = content
        .dyn_ref::<web_sys::HtmlElement>()
        .map_or(0.0, |content| f64::from(content.offset_height()));
    let height = height.min(max_height);
    Some(Placement {
        left: bounds.right() + 8.0,
        top: top.max(bounds.top().min(bottom - height)),
        max_height,
    })
}

/// Keeps the panel in its place for as long as it is open, and closes it when its card is gone.
fn use_placement(open: Signal<bool>, card: &ElementRef, content: &ElementRef) -> Option<Placement> {
    let mut open = open;
    let placed = use_signal(|| None::<Placement>);
    let place: Rc<dyn Fn()> = {
        let (card, content) = (card.clone(), content.clone());
        use_hook(move || {
            Rc::new(move || {
                let next = placement(&card, &content);
                if next.is_some() && *placed.peek() != next {
                    let mut placed = placed;
                    placed.set(next);
                }
            })
        })
    };
    {
        let (place, content) = (Rc::clone(&place), content.clone());
        use_effect_on(open(), move |open| {
            if !open {
                return None;
            }
            place();
            let resized = Rc::clone(&place);
            let watch = SizeWatch::new(move || resized());
            if let (Some(watch), Some(content)) = (&watch, content.get()) {
                watch.watch(&content);
            }
            let window = page::window()?;
            Some((watch, Listener::bubble(&window, "resize", move |_| place())))
        });
    }
    {
        // A scroll does not rise, so it is caught on its way down. Only one that moves the card matters.
        let card = card.clone();
        use_document_capture(open(), "scroll", move |event| {
            let (Some(card), Some(scrolled)) = (card.get(), event.target()) else {
                return;
            };
            if scrolled.is_instance_of::<web_sys::Document>() {
                place();
            } else if let Some(scrolled) = scrolled.dyn_ref::<WebElement>()
                && scrolled.contains(Some(&card))
            {
                if is_seen_in(&card, scrolled) {
                    place();
                } else {
                    open.set(false);
                }
            }
        });
    }
    placed()
}

#[component]
pub fn KnowledgeGraphIndexCard(
    index: KnowledgeGraphIndexSummary,
    coverage: KnowledgeGraphCoverageSummary,
    semantic_available: bool,
    edge_count: usize,
    /// Not there in a window with no settings.
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    let mut open = use_signal(|| false);
    let (card, popover, content) = (use_element_ref(), use_element_ref(), use_element_ref());
    let source_lines = use_index_source_lines(&index, semantic_available);
    let map_lines = index_map_lines(edge_count, &coverage, index.storage_bytes);
    let setting = setting_props!("knowledgeGraph.indexingEnabled");
    let placed = use_placement(open, &card, &content);
    use_outside_press(open(), [&popover, &card], move || open.set(false));
    use_escape(open(), move |event| {
        // The graph under it stays open.
        event.stop_propagation();
        open.set(false);
    });
    // Out of sight until it is measured.
    let (left, top) = placed.map_or((0.0, 0.0), |placed| (placed.left, placed.top));
    rsx! {
        div { onmounted: move |event| card.keep(&event), class: CARD_CLASS,
            SectionHeader {
                icon: rsx! {
                    Icon { icon: DATABASE, size: 13.0, "aria-hidden": "true" }
                },
                label: t!("Index"),
                collapsed: !open(),
                ontoggle: move |()| open.toggle(),
                test_id: "knowledge-graph-index-toggle",
                opens: SectionOpens::Side,
            }
        }
        OverlayPopover {
            open: open(),
            popover,
            portal: true,
            transform_origin: "left top",
            class: "fixed z-[2147483646] w-[360px] overflow-y-auto rounded-lg bg-surface-raised shadow-xl",
            left: "{left}px",
            top: "{top}px",
            max_height: placed.map(|placed| format!("{}px", placed.max_height)),
            visibility: placed.is_none().then_some("hidden"),
            "data-testid": "knowledge-graph-index-panel",
            div { onmounted: move |event| content.keep(&event),
                SettingsCard {
                    icon: rsx! {
                        Icon { icon: DATABASE, size: 16.0 }
                    },
                    label: setting.label,
                    description: setting.description,
                    CardSourceList {
                        read_only: true,
                        lines: source_lines,
                        test_id: "knowledge-graph-index-sources",
                    }
                    CardSourceList {
                        read_only: true,
                        lines: map_lines,
                        test_id: "knowledge-graph-index-facts",
                    }
                    if let Some(onopensettings) = onopensettings {
                        OpenSettingsButton {
                            onclick: move |()| {
                                open.set(false);
                                onopensettings.call(());
                            },
                            test_id: "knowledge-graph-index-settings",
                        }
                    }
                }
            }
        }
    }
}

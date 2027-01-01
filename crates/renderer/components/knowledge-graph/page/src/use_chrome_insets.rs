//! How much of the map the panels on it cover: `useChromeInsets.ts`.
//!
//! The map fills the screen and the panels lie on it. What the camera aims at is the part between them. A panel counts
//! when it names its edge in `data-graph-chrome`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{ElementRef, Listener, SizeWatch, all_in};
use kangentic_ui_stores_board::screen::{use_effect_after_children, use_effect_on};
use web_sys::Element as WebElement;

use crate::knowledge_graph_canvas::knowledge_graph_scene::ViewportInsets;

/// Between a panel and what the map draws beside it.
const CHROME_CLEARANCE: f64 = 12.0;

/// Where something is in the window, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Bounds {
    fn of(element: &WebElement) -> Self {
        let bounds = element.get_bounding_client_rect();
        Self {
            left: bounds.left(),
            top: bounds.top(),
            right: bounds.right(),
            bottom: bounds.bottom(),
        }
    }

    fn is_empty(&self) -> bool {
        self.right == self.left || self.bottom == self.top
    }
}

/// What panels, each with the edge it names, cover of the map in `root`. `None` for a map with no size.
#[must_use]
pub fn covered(
    root: Bounds,
    panels: impl IntoIterator<Item = (String, Bounds)>,
) -> Option<ViewportInsets> {
    if root.is_empty() {
        return None;
    }
    let mut insets = ViewportInsets::default();
    for (edge, panel) in panels {
        // One that is not shown covers nothing.
        if panel.is_empty() {
            continue;
        }
        let (side, reach) = match edge.as_str() {
            "left" => (&mut insets.left, panel.right - root.left),
            "right" => (&mut insets.right, root.right - panel.left),
            "top" => (&mut insets.top, panel.bottom - root.top),
            "bottom" => (&mut insets.bottom, root.bottom - panel.top),
            _ => continue,
        };
        *side = side.max(reach + CHROME_CLEARANCE);
    }
    Some(insets)
}

/// What the panels in `root` cover. `revision` is another text whenever other panels are there. `is_mounted` is true from
/// the first time the graph is read, and stays so.
///
/// The original starts to watch once, when the component is first drawn. Its code usually arrives after the graph is
/// read, so the map is there by then. The port has nothing to load and draws the notice of the read first, so it
/// starts when that ends. Kept from the original: with no map at that moment, as while it is still built, a map that
/// comes later is measured only when `revision` changes, and its size is never watched.
pub fn use_chrome_insets(root: &ElementRef, is_mounted: bool, revision: String) -> ViewportInsets {
    let insets = use_signal(ViewportInsets::default);
    let measure = {
        let root = root.clone();
        use_hook(move || {
            Rc::new(move || {
                let Some(root) = root.get() else {
                    return;
                };
                let panels = all_in(&root, "[data-graph-chrome]")
                    .into_iter()
                    .map(|panel| {
                        let edge = panel.get_attribute("data-graph-chrome").unwrap_or_default();
                        (edge, Bounds::of(&panel))
                    });
                let next = covered(Bounds::of(&root), panels);
                // The same again would aim the camera again.
                if let Some(next) = next.filter(|next| *insets.peek() != *next) {
                    let mut insets = insets;
                    insets.set(next);
                }
            })
        })
    };

    {
        let measure = Rc::clone(&measure);
        // The map is made, and drawn once, before it hears of the panels, as in React.
        use_effect_after_children((is_mounted, revision), move |_| measure());
    }
    {
        let (root, measure) = (root.clone(), Rc::clone(&measure));
        // After the map watches its own size. A browser tells them in that order, and the map takes its first view with
        // the panels as they were.
        use_effect_after_children(is_mounted, move |is_mounted| {
            let root = root.get().filter(|_| *is_mounted)?;
            let watch = SizeWatch::new(move || measure())?;
            watch.watch(&root);
            Some(watch)
        });
    }
    {
        // A panel that slides in is still outside when it is measured first.
        let root = root.clone();
        use_effect_on(is_mounted, move |is_mounted| {
            let root = root.get().filter(|_| *is_mounted)?;
            Some(Listener::bubble(&root, "animationend", move |_| measure()))
        });
    }
    insets()
}

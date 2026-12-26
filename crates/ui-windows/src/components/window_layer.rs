//! A layer: the overlay that its windows, seams and preview are drawn in, inside a host of its own on the page.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef, SizeWatch, use_element_ref};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::board::BoardView;
use kangentic_ui_stores_board::screen::use_effect_after_children;
use kangentic_ui_task_detail::BoardTaskDetailHost;
use web_sys::{Comment, Element as WebElement};

use super::footprint_resizer::{FootprintEdge, FootprintPlace, FootprintResizer};
use super::snap_preview::SnapPreview;
use super::tile_splitter::{SeamPlace, TileSplitter};
use super::window_frame::WindowFrame;
use crate::app::use_windows_app;
use crate::bridge::use_browser_download_toast::use_browser_download_toast;
use crate::bridge::use_browser_pane_request_bridge::use_browser_pane_request_bridge;
use crate::bridge::use_click_outside_to_close::{DismissScope, use_click_outside_to_close};
use crate::bridge::use_conversation_window_bridge::use_conversation_window_bridge;
use crate::bridge::use_detail_ownership_sync::{board_detail_ownership, use_detail_ownership_sync};
use crate::bridge::use_task_detail_window_bridge::use_task_detail_window_bridge;
use crate::bridge::use_window_auto_close_on_done::use_window_auto_close_on_done;
use crate::bridge::use_window_focus_reconcile::use_window_focus_reconcile;
use crate::bridge::use_window_session_claims::use_window_session_claims;
use crate::bridge::use_workspace_persistence::use_workspace_persistence;
use crate::bridge::window_parking::{should_park_task_detail_window_on_close, use_parked_window_reaper};
use crate::context::{
    RevealTask, WindowManagerLayerOptions, use_window_manager, use_window_manager_provider,
};
use crate::dnd::use_window_resize::{DEFAULT_MIN_HEIGHT_PX, DEFAULT_MIN_WIDTH_PX};
use crate::store::geometry::ContainerSize;
use crate::store::types::ManagedWindow;
use crate::store::window_store::WindowManager;
use crate::tiling::resolve_layout::{LayoutOptions, TILE_GAP_PX, resolve_tile_layout};

/// How wide a seam is to the pointer.
const TILE_SEAM_PX: f64 = 10.0;

/// `getPortalHost`: the element of that id at the end of the page, made when there is none. `None` with no page.
///
/// It is at the end of Dioxus' own root, which is `body` in the app, because Dioxus listens on that root.
#[must_use]
pub fn portal_host(host_id: &str) -> Option<WebElement> {
    let document = page::document()?;
    let host = match document.get_element_by_id(host_id) {
        Some(host) => host,
        None => {
            let root = document.query_selector("[data-dioxus-id='0']").ok()??;
            let host = document.create_element("div").ok()?;
            host.set_id(host_id);
            root.append_child(&host).ok()?;
            host
        }
    };
    // A click in here is never one beside the windows.
    host.set_attribute("data-window-layer-root", "").ok()?;
    Some(host)
}

/// The overlay, moved into its host, and the mark in the place it came from.
struct Hosted {
    overlay: WebElement,
    mark: Comment,
}

impl Hosted {
    fn new(overlay: &WebElement, host: &WebElement) -> Option<Self> {
        let mark = page::document()?.create_comment("window layer");
        overlay.replace_with_with_node_1(&mark).ok()?;
        host.append_child(overlay).ok()?;
        Some(Self {
            overlay: overlay.clone(),
            mark,
        })
    }
}

impl Drop for Hosted {
    /// Back to its place, so that it goes with the elements around it.
    fn drop(&mut self) {
        let _ = self.mark.replace_with_with_node_1(&self.overlay);
    }
}

fn size_of(overlay: &WebElement) -> ContainerSize {
    ContainerSize {
        width: f64::from(overlay.client_width()),
        height: f64::from(overlay.client_height()),
    }
}

/// The windows of `manager`, over the page.
#[component]
pub fn WindowManagerLayer(
    /// It has to stay the same one as long as the layer is on the page.
    manager: WindowManager,
    /// What the layer is first drawn with counts.
    layer: WindowManagerLayerOptions,
    portal_host_id: &'static str,
    /// An element of the caller to draw the layer in, in place of the one `portal_host_id` names. It has to be there
    /// when the layer is first drawn. Where a click beside the windows closes one, it is in an element with
    /// `data-window-layer-root`. The task of a window of its own has none, or Escape would never close that window.
    portal_host: Option<ElementRef>,
    overlay_test_id: &'static str,
    overlay_class_name: String,
    /// Whether the layer is out of sight and nothing in it can be used.
    #[props(default)]
    overlay_inert: bool,
    /// Components that draw nothing and keep the windows and the app's stores together.
    #[props(default = VNode::empty())]
    bridges: Element,
    /// Drawn behind the windows.
    #[props(default = VNode::empty())]
    backdrop: Element,
) -> Element {
    use_window_manager_provider(&manager, &layer);
    rsx! {
        WindowManagerSurface {
            portal_host_id,
            portal_host,
            overlay_test_id,
            overlay_class_name,
            overlay_inert,
            bridges,
            backdrop,
        }
    }
}

#[component]
fn WindowManagerSurface(
    portal_host_id: &'static str,
    portal_host: Option<ElementRef>,
    overlay_test_id: &'static str,
    overlay_class_name: String,
    overlay_inert: bool,
    bridges: Element,
    backdrop: Element,
) -> Element {
    let app = use_windows_app();
    let context = use_window_manager();
    let (manager, layer) = (context.manager, context.layer);
    let overlay = use_element_ref();
    let mut container = use_signal(ContainerSize::default);
    let hosted = use_hook(|| Rc::new(RefCell::new(None::<(Option<SizeWatch>, Option<Hosted>)>)));
    use_drop({
        let hosted = Rc::clone(&hosted);
        move || drop(hosted.take())
    });

    use_effect_after_children((), {
        let (mounts, manager) = (app.layers.mounts.clone(), manager.clone());
        move |()| mounts.mark_mounted(&manager)
    });

    let windows = use_store(manager.store(), |state| state.windows.clone());
    let tile_tree = use_store(manager.store(), |state| state.tile_tree.clone());
    let tile_tree_rect = use_store(manager.store(), |state| state.tile_tree_rect);
    let tiles_shown = use_store(manager.store(), |state| state.expanded_window_id.is_none());
    let container_size = container();
    let has_size = container_size.width > 0.0;

    let tree_size = ContainerSize {
        width: tile_tree_rect.w * container_size.width,
        height: tile_tree_rect.h * container_size.height,
    };
    let options = LayoutOptions {
        gap_px: TILE_GAP_PX,
        seam_px: TILE_SEAM_PX,
        left: tile_tree_rect.x * container_size.width,
        top: tile_tree_rect.y * container_size.height,
        min_pane: layer.host_arranged.then_some(layer.min_size),
    };
    let laid_out = tile_tree.clone().filter(|_| has_size);
    let layout = use_memo_with((laid_out, tree_size, options), |(tree, size, options)| {
        let tree = tree.as_ref()?;
        Some(Rc::new(resolve_tile_layout(tree, *size, *options)))
    });

    let seams = tile_tree.iter().filter(|_| tiles_shown).flat_map(|tree| {
        let seams = layout.iter().flat_map(|layout| &layout.seams);
        seams.map(move |seam| SeamPlace {
            seam: seam.clone(),
            tile_tree: tree.clone(),
            tree_size,
            options,
        })
    });
    // The Command Terminal always fills its panel, so its tiles have no outer edge to pull.
    let edges = tile_tree
        .iter()
        .filter(|_| has_size && !layer.host_arranged)
        .flat_map(|tree| {
            FootprintEdge::ALL.map(|edge| FootprintPlace {
                edge,
                tile_tree: tree.clone(),
                tile_tree_rect,
                container: container_size,
                gap_px: TILE_GAP_PX,
                seam_px: TILE_SEAM_PX,
            })
        });
    let place_of = |id: &str| layout.as_ref().and_then(|layout| layout.rects.get(id).copied());

    let place = {
        let overlay = overlay.clone();
        move |event: MountedEvent| {
            let Some(element) = page::mounted(&event) else {
                return;
            };
            overlay.set(Some(element.clone()));
            if hosted.borrow().is_some() {
                return;
            }
            let host = match &portal_host {
                Some(host) => host.get(),
                None => self::portal_host(portal_host_id),
            };
            let moved = host.and_then(|host| Hosted::new(&element, &host));
            let mut measure = {
                let element = element.clone();
                move || {
                    let size = size_of(&element);
                    if *container.peek() != size {
                        container.set(size);
                    }
                }
            };
            measure();
            let watch = SizeWatch::new(measure);
            if let Some(watch) = &watch {
                watch.watch(&element);
            }
            hosted.replace(Some((watch, moved)));
        }
    };

    // Dioxus puts what comes before or after a component beside its first and its last node, and the overlay does
    // not stay in its place.
    rsx! {
        {VNode::empty()}
        {bridges}
        div {
            onmounted: place,
            // An element with a listener has Dioxus' id. Without one, an event in here would seem to come from the
            // page's root.
            onclick: |_| {},
            "data-testid": overlay_test_id,
            class: overlay_class_name,
            "inert": overlay_inert.then_some(kangentic_ui_kit::INERT),
            "data-terminal-layout-scope": (!layer.host_arranged).then_some(""),
            {backdrop}
            // In the order they were opened. A window that moves among its siblings loses its terminal's picture and
            // its page, so the front one is only drawn over the others.
            for window in windows.values() {
                WindowFrame {
                    key: "{window.id}",
                    window: window.clone(),
                    container_size,
                    overlay: overlay.clone(),
                    tiled_rect: place_of(&window.id),
                }
            }
            for at in seams {
                TileSplitter { key: "{at.seam.key()}", at, overlay: overlay.clone() }
            }
            for at in edges {
                FootprintResizer { key: "footprint-{at.edge.as_str()}", at, overlay: overlay.clone() }
            }
            SnapPreview {}
        }
        {VNode::empty()}
    }
}

/// What keeps the board's windows together with the app's stores. A page has it once.
#[component]
pub fn BoardBridges() -> Element {
    let app = use_windows_app();
    use_task_detail_window_bridge(&app);
    use_browser_pane_request_bridge(&app);
    use_browser_download_toast(&app);
    use_conversation_window_bridge(&app);
    use_window_session_claims(&app);
    use_detail_ownership_sync(&app, board_detail_ownership(&app));
    use_window_auto_close_on_done(&app);
    use_window_focus_reconcile(&app);
    use_workspace_persistence(&app);
    use_click_outside_to_close(DismissScope::Board);
    use_parked_window_reaper(&app);
    VNode::empty()
}

/// The windows of the board, over the board. The backlog hides them and ends nothing in them.
#[component]
pub fn WindowLayer() -> Element {
    let app = use_windows_app();
    let hidden_by_view = use_store(&app.board, |board| board.active_view == BoardView::Backlog);
    let reveal = use_callback({
        let host = Rc::clone(&app.host);
        move |task: RevealTask| host.set_detail_task_id(Some(&task.task_id))
    });
    let parks = use_callback({
        let sessions = app.sessions.clone();
        move |window: Shared<ManagedWindow>| should_park_task_detail_window_on_close(&sessions.get(), &window)
    });
    // The first is `BESIDE_RAIL_CLASS`: the rail is never covered.
    let overlay_class_name = if hidden_by_view {
        "fixed left-16 right-0 top-10 bottom-9 z-40 pointer-events-none opacity-0"
    } else {
        "fixed left-16 right-0 top-10 bottom-9 z-40 pointer-events-none"
    };
    let layer = WindowManagerLayerOptions {
        min_size: ContainerSize {
            width: DEFAULT_MIN_WIDTH_PX,
            height: DEFAULT_MIN_HEIGHT_PX,
        },
        reveal_task_detail: Some(reveal),
        should_park_on_close: Some(parks),
        ..WindowManagerLayerOptions::default()
    };
    rsx! {
        // Around the windows only. What the bridges do needs no host.
        BoardTaskDetailHost {
            WindowManagerLayer {
                manager: app.layers.board.clone(),
                layer,
                portal_host_id: "window-layer-root",
                overlay_test_id: "window-overlay",
                overlay_class_name,
                overlay_inert: hidden_by_view,
                bridges: rsx! {
                    BoardBridges {}
                },
            }
        }
    }
}

//! The map: a cloud of conversations to fly through, with its names, its cards and its camera toolbar.
//! `KnowledgeGraphCanvas.tsx`.
//!
//! The component draws what stands still. The scene and its frames are in [`crate::knowledge_graph_canvas::use_knowledge_graph_scene`], and a
//! frame moves the names itself.

pub mod active_clustering;
pub mod answer_focus;
pub mod cards;
pub mod color_mode_availability;
pub mod compose_islands;
pub mod facts;
pub mod knowledge_graph_scene;
pub mod labels;
mod legend;
mod overlay;
pub mod scene_host;
pub mod styles;
pub mod use_graph_view;
pub mod use_knowledge_graph_scene;

use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_graph_view::color::{Linear, WHITE, from_css};
use kangentic_i18n::t;
use kangentic_shared_types::{
    KnowledgeGraphCluster, KnowledgeGraphGranularity, KnowledgeGraphProjection, Number,
};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::{
    self, ElementRef, SizeWatch, WebEvent as _, use_document_capture, use_element_ref,
};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{KEYBOARD, ROTATE_CCW};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use web_sys::wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlElement};

use self::cards::{HoverCard, PointerPlace, RegionHoverCard};
use self::facts::node_set_key;
use self::labels::{NODE_LABEL_POOL, Names, island_anchors, with_label_room};
use self::legend::CameraLegend;
use self::overlay::{Overlay, Press};
use self::styles::{LastPointed, Look, Ranks, drawn_count};
use crate::app::use_knowledge_graph_app;
use crate::knowledge_graph_canvas::active_clustering::{DEFAULT_GRANULARITY, resolve_clustering};
use crate::knowledge_graph_canvas::color_mode_availability::KnowledgeGraphColorMode;
use crate::knowledge_graph_canvas::compose_islands::Island;
use crate::knowledge_graph_canvas::knowledge_graph_scene::{ViewportInsets, cluster_hue};
use crate::knowledge_graph_canvas::scene_host::ViewInputs;
use crate::knowledge_graph_canvas::use_knowledge_graph_scene::{
    CameraMemory, GraphSceneOptions, KnowledgeGraphSceneHandle, use_knowledge_graph_scene,
};
use crate::page_parts::{focus_in_place, is_motion_reduced};
use kangentic_graph_view::web::client_point;

/// How far the pointer may go before a click is a drag. A hand moves a little when it lets go.
const DRAG_SLOP_PX: f64 = 3.0;
const LINKS_OPACITY: f64 = 0.14;

/// Reads any color a style can have, by letting a canvas write it down again.
#[derive(Default)]
struct ColorParser(OnceCell<Option<CanvasRenderingContext2d>>);

impl ColorParser {
    /// The color as `#rrggbb` or `rgba(..)`. The same text again where there is no canvas.
    fn normalize(&self, css: &str) -> String {
        let context = self.0.get_or_init(|| {
            let canvas = page::document()?.create_element("canvas").ok()?;
            let canvas = canvas.dyn_into::<HtmlCanvasElement>().ok()?;
            canvas.get_context("2d").ok()??.dyn_into().ok()
        });
        let Some(context) = context else {
            return css.to_owned();
        };
        // A color it cannot read leaves the last one there.
        context.set_fill_style_str("#000000");
        context.set_fill_style_str(css);
        context
            .fill_style()
            .as_string()
            .unwrap_or_else(|| css.to_owned())
    }

    fn linear(&self, css: &str) -> Linear {
        from_css(&self.normalize(css)).unwrap_or(WHITE)
    }
}

fn read_css_color(element: &web_sys::Element, token: &str, fallback: &str) -> String {
    let value = page::window()
        .and_then(|window| window.get_computed_style(element).ok().flatten())
        .and_then(|style| style.get_property_value(token).ok())
        .map(|value| value.trim().to_owned());
    value
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// The colors of the theme that the map is drawn with.
#[derive(Clone, PartialEq)]
struct ThemeColors {
    edge: String,
    accent: String,
}

/// What the styles of the nodes come from.
#[derive(Clone, PartialEq)]
struct StyleInputs {
    projection: Shared<KnowledgeGraphProjection>,
    granularity: KnowledgeGraphGranularity,
    color_mode: KnowledgeGraphColorMode,
    accent: String,
    highlighted: Option<Shared<IndexSet<usize>>>,
    strengths: Option<Shared<HashMap<usize, f64>>>,
    ringed: Option<Shared<HashSet<usize>>>,
    selected: Option<usize>,
    hovered: Option<usize>,
}

impl StyleInputs {
    fn look<'map>(&'map self, ranks: &'map Ranks) -> Look<'map> {
        Look {
            nodes: &self.projection.nodes,
            ranks,
            granularity: self.granularity,
            color_mode: self.color_mode,
            accent: &self.accent,
            highlighted: self.highlighted.as_deref(),
            strengths: self.strengths.as_deref(),
            ringed: self.ringed.as_deref(),
            selected: self.selected,
            hovered: self.hovered,
        }
    }
}

/// What the pointer is on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Hover {
    pub node: Option<usize>,
    /// The region whose name it is on, when it is on no node.
    pub region: Option<Number>,
}

impl Hover {
    /// A region's name hides what is behind it, so nobody means that.
    pub fn at(region: Option<Number>, node: impl FnOnce() -> Option<usize>) -> Self {
        let node = if region.is_some() { None } else { node() };
        Self { node, region }
    }
}

/// Finds what is at a place of the window.
#[derive(Clone)]
struct Finder {
    container: ElementRef,
    overlay: Rc<Overlay>,
    graph: KnowledgeGraphSceneHandle,
}

impl Finder {
    fn on_map(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let bounds = self.container.get()?.get_bounding_client_rect();
        Some((x - bounds.left(), y - bounds.top()))
    }

    fn region(&self, x: f64, y: f64) -> Option<Number> {
        let (x, y) = self.on_map(x, y)?;
        self.overlay.placement.borrow().region_at(x, y)
    }

    /// The node itself, or else the one whose title is there.
    fn node(&self, x: f64, y: f64) -> Option<usize> {
        self.dot(x, y).or_else(|| {
            let (x, y) = self.on_map(x, y)?;
            self.overlay.placement.borrow().title_at(x, y)
        })
    }

    fn dot(&self, x: f64, y: f64) -> Option<usize> {
        let bounds = self.container.get()?.get_bounding_client_rect();
        if bounds.width() == 0.0 || bounds.height() == 0.0 {
            return None;
        }
        let across = ((x - bounds.left()) / bounds.width()) * 2.0 - 1.0;
        let up = -((y - bounds.top()) / bounds.height()) * 2.0 + 1.0;
        self.graph
            .read_scene(|scene| scene.pick(across, up))
            .flatten()
    }

    fn pointer(&self, x: f64, y: f64) -> Option<PointerPlace> {
        let container = self.container.get()?;
        let (x, y) = self.on_map(x, y)?;
        Some(PointerPlace {
            x,
            y,
            container_width: f64::from(container.client_width()),
            container_height: f64::from(container.client_height()),
        })
    }
}

fn half_width(element: &ElementRef) -> Option<f64> {
    let element = element.get()?.dyn_into::<HtmlElement>().ok()?;
    Some(f64::from(element.offset_width()) / 2.0)
}

#[component]
pub fn KnowledgeGraphCanvas(
    projection: Shared<KnowledgeGraphProjection>,
    /// What a filter, a search or a question left. All the rest is not drawn.
    highlighted: Option<Shared<IndexSet<usize>>>,
    #[props(!optional)] selected_index: Option<usize>,
    onselect: Option<Callback<Option<usize>>>,
    /// With a chat open, the selection is the way back to it, so Reset view keeps it.
    #[props(default)]
    reset_keeps_selection: bool,
    /// A double click on a conversation.
    onactivate: Option<Callback<usize>>,
    #[props(default = true)] show_edges: bool,
    #[props(default = true)] show_labels: bool,
    #[props(default = true)] show_titles: bool,
    #[props(default = KnowledgeGraphColorMode::Cluster)] color_mode: KnowledgeGraphColorMode,
    #[props(default = DEFAULT_GRANULARITY)] granularity: KnowledgeGraphGranularity,
    /// What the panels cover.
    #[props(default)]
    chrome_insets: ViewportInsets,
    /// What the filters alone left, or `None` for all. The first view shows these.
    framing_indices: Option<Shared<Vec<usize>>>,
    /// How closely each lit node relates to the question, from 0 to 1.
    strengths: Option<Shared<HashMap<usize, f64>>>,
    /// What the agent's own searches found.
    ringed: Option<Shared<HashSet<usize>>>,
    /// What the camera flies to, when that is less than all that is lit.
    focus_indices: Option<Shared<Vec<usize>>>,
    /// The projects, when the map is of several.
    islands: Option<Shared<Vec<Island>>>,
    #[props(default = 1.0)] world_extent: f64,
    camera_memory: Option<CameraMemory>,
    camera_memory_key: Option<String>,
) -> Element {
    let app = use_knowledge_graph_app();
    let canvas = use_element_ref();
    let container = use_element_ref();
    let overlay = use_hook(|| Rc::new(Overlay::default()));
    let parser = use_hook(|| Rc::new(ColorParser::default()));

    // Both name places in one map. Another map has others there, so the pointer has to move first.
    let mut hover = use_signal(|| (projection.clone(), Hover::default()));
    let hovered = {
        let (map, hovered) = &*hover.read();
        if *map == projection {
            *hovered
        } else {
            Hover::default()
        }
    };
    let mut pointer = use_signal(PointerPlace::default);
    let mut is_dragging = use_signal(|| false);
    {
        let overlay = Rc::clone(&overlay);
        use_effect_on(projection.clone(), move |projection| {
            overlay.press.set(None);
            if hover.peek().0 != *projection {
                hover.set((projection.clone(), Hover::default()));
            }
        });
    }

    // There is a style to read only once the element is in the page.
    let theme = use_store(app.configs.store(), |state| state.shown_theme());
    let mut colors = use_signal(|| ThemeColors {
        edge: "#8b949e".to_owned(),
        accent: "#4ade80".to_owned(),
    });
    {
        let (container, parser) = (container.clone(), Rc::clone(&parser));
        use_effect_on(theme, move |_| {
            let Some(container) = container.get() else {
                return;
            };
            let read = ThemeColors {
                // The color of muted text. That of a border is too near to the map's own.
                edge: parser.normalize(&read_css_color(&container, "--color-fg-muted", "#8b949e")),
                accent: read_css_color(&container, "--kng-active", "#4ade80"),
            };
            if *colors.peek() != read {
                colors.set(read);
            }
        });
    }
    let ThemeColors { edge, accent } = colors();

    let clustering = resolve_clustering(&projection.clusterings, granularity);
    let shown_granularity = clustering.granularity;
    let regions: Vec<KnowledgeGraphCluster> = clustering.regions.to_vec();

    let island_list = islands.clone().filter(|islands| !islands.is_empty());
    let island_keys: Rc<Vec<String>> = {
        let names = island_list.iter().flat_map(|islands| islands.iter());
        let names: Vec<_> = names
            .map(|island| format!("{}:{}", island.name, island.start))
            .collect();
        Rc::new(unique_keys(names.iter().map(String::as_str)))
    };

    let on_frame = {
        let (container, overlay) = (container.clone(), Rc::clone(&overlay));
        let (projection, islands) = (projection.clone(), island_list.clone());
        let island_keys = Rc::clone(&island_keys);
        move |scene: &crate::knowledge_graph_canvas::knowledge_graph_scene::KnowledgeGraphScene| {
            let names = Names {
                islands: islands.as_deref().map_or(&[], Vec::as_slice),
                island_anchors: &overlay.island_anchors.borrow(),
                regions: resolve_clustering(&projection.clusterings, granularity).regions,
                nodes: &projection.nodes,
                positions: scene.positions(),
                labelled: &overlay.labelled.borrow(),
                show_labels,
                show_titles,
            };
            overlay.draw(scene, &container, &names, &island_keys);
        }
    };
    let graph = use_knowledge_graph_scene(GraphSceneOptions {
        canvas: canvas.clone(),
        container: container.clone(),
        projection: projection.clone(),
        granularity: shown_granularity,
        edge_color: edge,
        on_frame: Rc::new(on_frame),
        inputs: ViewInputs {
            insets: with_label_room(chrome_insets, show_titles, show_labels),
            framing_indices: framing_indices.map(|indices| indices.to_vec()),
            world_extent,
            camera_memory_key,
        },
        camera_memory,
    });

    {
        let (graph, overlay) = (graph.clone(), Rc::clone(&overlay));
        use_effect_on((graph.scene, islands.clone()), move |(_, islands)| {
            let islands = islands.as_ref().filter(|islands| !islands.is_empty());
            let anchors = islands.and_then(|islands| {
                graph.read_scene(|scene| island_anchors(islands, scene.positions()))
            });
            let has_anchors = anchors.is_some();
            overlay.island_anchors.replace(anchors.unwrap_or_default());
            if has_anchors {
                graph.request_render();
            }
        });
    }

    // The toolbar stays in the middle until a panel would be over it, for which its width has to be known.
    let toolbar = use_element_ref();
    let mut toolbar_half_width = use_signal(|| 0.0);
    {
        let toolbar = toolbar.clone();
        use_effect_on((), move |()| {
            let mut measure = {
                let toolbar = toolbar.clone();
                move || {
                    if let Some(half) =
                        half_width(&toolbar).filter(|half| *toolbar_half_width.peek() != *half)
                    {
                        toolbar_half_width.set(half);
                    }
                }
            };
            measure();
            let watch = SizeWatch::new(measure)?;
            watch.watch(&toolbar.get()?);
            Some(watch)
        });
    }

    let mut legend_open = use_signal(|| false);
    let legend = use_element_ref();
    let legend_button = use_element_ref();
    use_document_capture(legend_open(), "keydown", move |event| {
        // It closes the legend, and not the map under it.
        if page::is_key(&event, "Escape") {
            event.stop_propagation();
            legend_open.set(false);
        }
    });
    {
        let (legend, legend_button) = (legend.clone(), legend_button.clone());
        use_document_capture(legend_open(), "pointerdown", move |event| {
            let target = page::target_node(&event);
            if !legend.contains(target.as_ref()) && !legend_button.contains(target.as_ref()) {
                legend_open.set(false);
            }
        });
    }

    // What is selected is what a drag turns around. A new scene has forgotten it.
    {
        let graph = graph.clone();
        use_effect_on((selected_index, graph.scene), move |(selected, _)| {
            graph.set_orbit_anchor(*selected);
        });
    }

    let ranks = use_memo_with(projection.clone(), |projection| {
        Rc::new(Ranks::of(&projection.nodes, &projection.edges))
    });
    let style_inputs = StyleInputs {
        projection: projection.clone(),
        granularity: shown_granularity,
        color_mode,
        accent,
        highlighted: highlighted.clone(),
        strengths,
        ringed,
        selected: selected_index,
        hovered: hovered.node,
    };
    let (styles, drawn_count) = {
        let (ranks, parser) = (Rc::clone(&ranks), Rc::clone(&parser));
        use_memo_with(style_inputs.clone(), move |inputs| {
            // Few colors for many nodes, and each one is a question to the browser.
            let known = std::cell::RefCell::new(HashMap::<String, Linear>::new());
            let linear = |css: &str| {
                if let Some(color) = known.borrow().get(css) {
                    return *color;
                }
                let color = parser.linear(css);
                known.borrow_mut().insert(css.to_owned(), color);
                color
            };
            let styles = inputs.look(&ranks).styles(linear);
            let count = drawn_count(&styles);
            (Rc::new(styles), count)
        })
    };
    let last_pointed = use_hook(|| Rc::new(LastPointed::default()));
    {
        let (graph, overlay) = (graph.clone(), Rc::clone(&overlay));
        use_effect_on((style_inputs, graph.scene), move |(inputs, _)| {
            overlay
                .labelled
                .replace(inputs.look(&ranks).labelled(&styles));
            let eases = last_pointed.eases(inputs.hovered, inputs.selected);
            graph.change_scene(|scene| {
                scene.set_node_styles(&styles, eases, is_motion_reduced(), page::now());
            });
        });
    }
    {
        let graph = graph.clone();
        use_effect_on((show_edges, graph.scene), move |(show_edges, _)| {
            let opacity = if *show_edges { LINKS_OPACITY } else { 0.0 };
            graph.change_scene(|scene| scene.set_edge_opacity(opacity));
        });
    }
    {
        let graph = graph.clone();
        let placed = (
            projection.clone(),
            granularity,
            islands.clone(),
            show_labels,
            show_titles,
        );
        use_effect_on(placed, move |_| graph.request_render());
    }

    // Whatever changes what the map shows, the camera flies there, and back again when nothing is left of it.
    let fly_target: Option<Vec<usize>> = focus_indices
        .filter(|indices| !indices.is_empty())
        .map(|indices| indices.to_vec())
        .or_else(|| {
            let lit = highlighted.as_ref().filter(|lit| !lit.is_empty())?;
            Some(lit.iter().copied().collect())
        });
    let fly_key = fly_target
        .as_ref()
        .map(|target| node_set_key(target.iter().copied()));
    let flew_to_target = use_hook(|| Rc::new(Cell::new(false)));
    {
        let graph = graph.clone();
        use_effect_on((fly_key, graph.scene), move |(_, scene)| {
            if scene.is_none() {
                return;
            }
            if let Some(target) = fly_target {
                flew_to_target.set(true);
                graph.frame_nodes(&target);
            } else if flew_to_target.replace(false) {
                graph.reset_view();
            }
        });
    }

    let reset_view = {
        let graph = graph.clone();
        move |_| {
            let deselect = onselect.filter(|_| selected_index.is_some() && !reset_keeps_selection);
            let Some(deselect) = deselect else {
                return graph.reset_view();
            };
            deselect.call(None);
            // The panel of the conversation goes, and only then is there all the room to fit the map to.
            let graph = graph.clone();
            page::next_frame(move || graph.reset_view());
        }
    };

    let finder = Finder {
        container: container.clone(),
        overlay: Rc::clone(&overlay),
        graph: graph.clone(),
    };
    let let_go = {
        let overlay = Rc::clone(&overlay);
        move || {
            overlay.press.set(None);
            is_dragging.set(false);
        }
    };
    let set_hover = {
        let projection = projection.clone();
        move |next: Hover| {
            if next != hovered {
                hover.set((projection.clone(), next));
            }
        }
    };
    let press = {
        let (finder, overlay, canvas) = (finder.clone(), Rc::clone(&overlay), canvas.clone());
        move |event: PointerEvent| {
            let Some((x, y)) = event.web().as_ref().and_then(client_point) else {
                return;
            };
            overlay.did_drag.set(false);
            overlay.press.set(Some(Press {
                x,
                y,
                hit: finder.node(x, y),
            }));
            is_dragging.set(true);
            if let Some(canvas) = canvas.get() {
                focus_in_place(&canvas);
            }
        }
    };
    let point = {
        let (finder, overlay) = (finder.clone(), Rc::clone(&overlay));
        let mut set_hover = set_hover.clone();
        move |event: PointerEvent| {
            let Some((x, y)) = event.web().as_ref().and_then(client_point) else {
                return;
            };
            if let Some(press) = overlay.press.get() {
                if (x - press.x).abs() > DRAG_SLOP_PX || (y - press.y).abs() > DRAG_SLOP_PX {
                    overlay.did_drag.set(true);
                }
                return;
            }
            let hover = Hover::at(finder.region(x, y), || finder.node(x, y));
            if hover != Hover::default()
                && let Some(place) = finder
                    .pointer(x, y)
                    .filter(|place| *pointer.peek() != *place)
            {
                pointer.set(place);
            }
            set_hover(hover);
        }
    };
    let release = {
        let overlay = Rc::clone(&overlay);
        let mut let_go = let_go.clone();
        move |event: PointerEvent| {
            let press = overlay.press.get();
            let_go();
            // The other buttons move the camera, even when they barely move.
            let is_click =
                !overlay.did_drag.get() && event.trigger_button() == Some(MouseButton::Primary);
            if let (Some(press), Some(onselect), true) = (press, onselect, is_click) {
                onselect.call(press.hit);
            }
        }
    };
    let cancel = {
        let mut let_go = let_go.clone();
        move |_: PointerEvent| let_go()
    };
    let leave = {
        let (mut let_go, mut set_hover) = (let_go, set_hover);
        move |_: PointerEvent| {
            let_go();
            set_hover(Hover::default());
        }
    };
    let activate = move |event: MouseEvent| {
        let place = event.web().as_ref().and_then(client_point);
        let hit = place.and_then(|(x, y)| finder.node(x, y));
        if let (Some(hit), Some(onactivate)) = (hit, onactivate) {
            onactivate.call(hit);
        }
    };

    let hovered_node = hovered
        .node
        .and_then(|index| projection.nodes.get(index))
        .cloned();
    let region_named = |id: Number| regions.iter().find(|region| region.id == id).cloned();
    let cursor = if is_dragging() {
        "cursor:grabbing"
    } else if hovered.node.is_some() {
        "cursor:pointer"
    } else {
        "cursor:grab"
    };
    let half = toolbar_half_width();
    let toolbar_left = format!(
        "left:clamp({}px, 50%, calc(100% - {}px))",
        Number::new(chrome_insets.left + half),
        Number::new(chrome_insets.right + half)
    );
    rsx! {
        div {
            onmounted: move |event| container.keep(&event),
            class: "@container absolute inset-0 overflow-hidden",
            // A drag here moves the camera, and is no click beside a window.
            "data-no-dismiss": "true",
            "data-testid": "knowledge-graph-canvas",
            "data-view-mode": "3d",
            "data-drawn-count": "{drawn_count}",
            if graph.is_unavailable {
                div {
                    class: "absolute inset-0 flex items-center justify-center p-8",
                    "data-testid": "knowledge-graph-webgl-unavailable",
                    div { class: "max-w-md text-center",
                        div { class: "mb-1 text-sm font-semibold text-fg", {t!("The map needs a GPU")} }
                        p { class: "text-sm text-fg-muted",
                            {t!("This machine could not provide a 3D drawing context, so the map cannot be drawn. Coverage and search still work.")}
                        }
                    }
                }
            }
            canvas {
                onmounted: move |event| canvas.keep(&event),
                tabindex: "-1",
                class: "block h-full w-full outline-none",
                style: cursor,
                onpointerdown: press,
                onpointermove: point,
                onpointerup: release,
                onpointercancel: cancel,
                onpointerleave: leave,
                ondoubleclick: activate,
            }
            div {
                class: "pointer-events-none absolute inset-0",
                "aria-hidden": if show_labels { "false" } else { "true" },
                for cluster in regions.clone() {
                    ClusterLabel {
                        key: "{cluster.id}",
                        is_tinted: color_mode == KnowledgeGraphColorMode::Cluster,
                        onmounted: {
                            let (overlay, id) = (Rc::clone(&overlay), cluster.id);
                            move |event: MountedEvent| overlay.keep_region(id, &event)
                        },
                        cluster,
                    }
                }
            }
            if let Some(islands) = island_list {
                div { class: "pointer-events-none absolute inset-0",
                    for (island, key) in islands.iter().zip(island_keys.iter().cloned()) {
                        div {
                            key: "{key}",
                            onmounted: {
                                let overlay = Rc::clone(&overlay);
                                move |event: MountedEvent| overlay.keep_island(key.clone(), &event)
                            },
                            class: "absolute left-0 top-0 whitespace-nowrap rounded-md border border-edge bg-surface-raised/90 px-2.5 py-1 text-xs font-semibold text-fg shadow-sm will-change-transform",
                            style: "opacity:0",
                            "data-testid": "knowledge-graph-island-label",
                            {island.name.clone()}
                        }
                    }
                }
            }
            div {
                class: "pointer-events-none absolute inset-0 overflow-hidden",
                "aria-hidden": "true",
                for slot in 0..NODE_LABEL_POOL {
                    div {
                        key: "{slot}",
                        onmounted: {
                            let overlay = Rc::clone(&overlay);
                            move |event: MountedEvent| overlay.keep_chip(slot, &event)
                        },
                        "data-testid": "knowledge-graph-node-title",
                        class: "absolute left-0 top-0 max-w-[15rem] truncate rounded bg-surface/45 px-1.5 py-0.5 text-[11px] text-fg-muted backdrop-blur-[2px] whitespace-nowrap",
                        style: "opacity:0",
                    }
                }
            }
            if let (None, Some(region)) = (hovered.node, hovered.region) {
                RegionHoverCard {
                    cluster: region_named(region),
                    projection: projection.clone(),
                    granularity: shown_granularity,
                    pointer: pointer(),
                }
            }
            if let Some(node) = hovered_node {
                HoverCard {
                    cluster: region_named(clustering.region_of(&node)),
                    node,
                    pointer: pointer(),
                }
            }
            div {
                onmounted: move |event| toolbar.keep(&event),
                "data-graph-chrome": "bottom",
                "data-testid": "knowledge-graph-camera-controls",
                class: "absolute bottom-3 flex -translate-x-1/2 items-center gap-0.5 rounded-lg border border-edge bg-surface-raised/90 p-1 shadow-xl backdrop-blur-md",
                style: toolbar_left,
                button {
                    r#type: "button",
                    onclick: reset_view,
                    onpointerdown: |event| page::stop(&event),
                    "data-testid": "knowledge-graph-reset-view",
                    class: "flex h-8 items-center gap-2 rounded-md px-3 text-xs font-medium text-fg transition-colors hover:bg-surface-hover cursor-pointer",
                    Icon { icon: ROTATE_CCW, size: 14.0 }
                    {t!("Reset view")}
                }
                span { class: "h-5 w-px bg-edge", "aria-hidden": "true" }
                Tooltip {
                    label: t!("Show the camera keys"),
                    enabled: !legend_open(),
                    draw: move |tip: Vec<Attribute>| {
                        let legend_button = legend_button.clone();
                        rsx! {
                            button {
                                onmounted: move |event| legend_button.keep(&event),
                                r#type: "button",
                                onclick: move |_| legend_open.toggle(),
                                onpointerdown: |event| page::stop(&event),
                                "aria-label": t!("Controls"),
                                "aria-expanded": if legend_open() { "true" } else { "false" },
                                "data-testid": "knowledge-graph-camera-toggle",
                                class: if legend_open() {
                                    "flex h-8 items-center gap-2 rounded-md px-3 text-xs transition-colors hover:bg-surface-hover hover:text-fg cursor-pointer bg-surface-hover text-fg"
                                } else {
                                    "flex h-8 items-center gap-2 rounded-md px-3 text-xs transition-colors hover:bg-surface-hover hover:text-fg cursor-pointer text-fg-muted"
                                },
                                ..tip,
                                Icon { icon: KEYBOARD, size: 14.0 }
                                span { class: "hidden @[1100px]:inline", {t!("Controls")} }
                            }
                        }
                    },
                }
                if legend_open() {
                    CameraLegend { element: legend }
                }
            }
        }
    }
}

#[component]
fn ClusterLabel(
    cluster: KnowledgeGraphCluster,
    is_tinted: bool,
    onmounted: Callback<MountedEvent>,
) -> Element {
    let color = if is_tinted {
        format!(
            "color:hsl({} 70% 80%)",
            Number::new(cluster_hue(cluster.id))
        )
    } else {
        "color:var(--color-fg)".to_owned()
    };
    rsx! {
        div {
            onmounted: move |event| onmounted.call(event),
            class: "absolute left-0 top-0 whitespace-nowrap will-change-transform",
            "data-testid": "knowledge-graph-cluster-label",
            "data-cluster": "{cluster.id}",
            style: "opacity:0",
            div {
                class: "rounded-md border border-edge/70 bg-surface-raised/90 px-2 py-1 text-[13px] font-semibold tracking-wide shadow-md backdrop-blur-sm",
                style: color,
                {cluster.label}
            }
        }
    }
}

//! The map's component: how the nodes look, where the names go, what the pointer is on, and the cards.

use dioxus::prelude::*;
use kangentic_graph_view::camera::Camera;
use kangentic_graph_view::color::{Linear, from_css};
use kangentic_graph_view::math::{Quaternion, Vector3};
use kangentic_shared_types::{
    KnowledgeGraphCluster, KnowledgeGraphGranularity, KnowledgeGraphNode, KnowledgeGraphProjection,
    Number,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::active_clustering::resolve_clustering;
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::cards::{
    HoverCard, PointerPlace, RegionHoverCard,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::facts::{
    format_compact_count, format_cost, format_cost_with_tokens, format_duration, node_set_key,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::knowledge_graph_scene::{
    ViewportInsets, WORLD_SIZE,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::labels::{
    Names, Placed, island_anchors, with_label_room,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::styles::{
    LastPointed, Look, Ranks, drawn_count,
};
use kangentic_ui_knowledge_graph::knowledge_graph_canvas::{Hover, KnowledgeGraphCanvas};
use kangentic_ui_knowledge_graph::use_chrome_insets::{Bounds, covered};
use kangentic_ui_stores::Shared;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::load;
use crate::look::{Insets, MapLook};
use crate::markup::assert_drawn;
use crate::scene::round;

#[test]
fn a_set_of_nodes_has_one_key_in_any_order() {
    for case in load("node-set-key") {
        case.assert_returns(&node_set_key(case.argument::<Vec<usize>>(0)));
    }
}

#[test]
fn facts() {
    for case in load("format-duration") {
        case.assert_returns(&format_duration(case.argument(0)));
    }
    for case in load("format-cost") {
        case.assert_returns(&format_cost(case.argument(0)));
    }
    for case in load("format-compact-count") {
        case.assert_returns(&format_compact_count(case.argument(0)));
    }
    for case in load("format-cost-with-tokens") {
        case.assert_returns(&format_cost_with_tokens(case.argument(0), case.argument(1)));
    }
}

fn shown_insets(
    ViewportInsets {
        left,
        right,
        top,
        bottom,
    }: ViewportInsets,
) -> Value {
    let [left, right, top, bottom] = [left, right, top, bottom].map(Number::new);
    json!({ "left": left, "right": right, "top": top, "bottom": bottom })
}

#[test]
fn room_for_names() {
    for case in load("label-room") {
        let base = case.argument::<Insets>(0).into();
        let room = with_label_room(base, case.argument(1), case.argument(2));
        case.assert_returns(&shown_insets(room));
    }
}

#[test]
fn what_the_panels_cover() {
    #[derive(Deserialize)]
    struct Rect {
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
    }
    let bounds = |rect: Rect| Bounds {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    for case in load("chrome-insets") {
        let panels: Vec<(String, Rect)> = case.argument(1);
        let panels = panels.into_iter().map(|(edge, rect)| (edge, bounds(rect)));
        let root = case.argument::<Option<Rect>>(0).map(bounds);
        let insets = root.and_then(|root| covered(root, panels));
        case.assert_returns(&shown_insets(insets.unwrap_or_default()));
    }
}

#[derive(Deserialize)]
struct Eye {
    position: [f64; 3],
    rotation: [f64; 4],
}

#[derive(Deserialize)]
struct Story {
    projection: KnowledgeGraphProjection,
    width: f64,
    height: f64,
    eye: Eye,
    accent: String,
    hovered: Option<usize>,
    places: Vec<(f64, f64)>,
    look: MapLook,
}

/// The recording's color for a text. It says which text that was.
fn color_of(css: &str) -> Linear {
    if css.starts_with('#') {
        return from_css(css).unwrap();
    }
    let mixed = css.encode_utf16().fold(0_u32, |mixed, unit| {
        (mixed * 31 + u32::from(unit)) & 0xff_ffff
    });
    from_css(&format!("#{mixed:06x}")).unwrap()
}

fn shown_at(at: Option<Placed>, text: Option<&str>) -> Option<Value> {
    let Placed { x, y, opacity } = at?;
    let [x, y, opacity] = [x, y, opacity].map(|value| Number::new(round(value)));
    Some(match text {
        Some(text) => json!({ "text": text, "x": x, "y": y, "opacity": opacity }),
        None => json!({ "x": x, "y": y, "opacity": opacity }),
    })
}

/// Where the canvas is in the recording's window.
const CORNER: (f64, f64) = (40.0, 10.0);

#[test]
fn frames() {
    for case in load("canvas-frame") {
        let story: Story = case.argument(0);
        let (map, look) = (&story.projection, &story.look);
        let clustering = resolve_clustering(&map.clusterings, look.granularity);
        let (ranks, strengths) = (Ranks::of(&map.nodes, &map.edges), look.strengths());
        let shown = Look {
            nodes: &map.nodes,
            ranks: &ranks,
            granularity: clustering.granularity,
            color_mode: look.color_mode(),
            accent: &story.accent,
            highlighted: look.highlighted.as_ref(),
            strengths: strengths.as_ref(),
            ringed: look.ringed.as_ref(),
            selected: look.selected_index,
            hovered: story.hovered,
        };
        let styles = shown.styles(color_of);
        let labelled = shown.labelled(&styles);

        let in_world = |place: Number| (place.get() - 0.5) * WORLD_SIZE;
        let positions: Vec<Vector3> = map
            .nodes
            .iter()
            .map(|node| Vector3::new(in_world(node.x), in_world(node.y), in_world(node.z)))
            .collect();
        let mut camera = Camera::new(45.0, story.width / story.height, 0.1, 4000.0);
        let ([x, y, z], [turn_x, turn_y, turn_z, turn_w]) =
            (story.eye.position, story.eye.rotation);
        camera.position = Vector3::new(x, y, z);
        camera.rotation = Quaternion {
            x: turn_x,
            y: turn_y,
            z: turn_z,
            w: turn_w,
        };
        camera.update_matrices();
        let islands = look.islands.as_deref().unwrap_or_default();
        let placement = Names {
            islands,
            island_anchors: &island_anchors(islands, &positions),
            regions: clustering.regions,
            nodes: &map.nodes,
            positions: &positions,
            labelled: &labelled,
            show_labels: look.show_labels,
            show_titles: look.show_titles,
        }
        .place(&camera, story.width, story.height);

        let pointed: Vec<Hover> = story
            .places
            .iter()
            .map(|&(x, y)| {
                let (x, y) = (x - CORNER.0, y - CORNER.1);
                Hover::at(placement.region_at(x, y), || placement.title_at(x, y))
            })
            .collect();
        // Drawn once with no scene, and once with it. After that each other node gives another look.
        let last_pointed = LastPointed::default();
        last_pointed.eases(None, look.selected_index);
        let mut hovered = vec![None];
        hovered.extend(story.hovered.map(Some));
        hovered.extend(pointed.iter().map(|hover| hover.node));
        hovered.dedup();
        // And the last one comes from other colors.
        hovered.extend(hovered.last().copied());
        let eases = hovered
            .iter()
            .map(|node| last_pointed.eases(*node, look.selected_index));
        let shown_styles = styles.iter().map(|style| {
            let [red, green, blue] = style.color;
            let numbers = [red, green, blue, style.scale, style.alpha, style.ring];
            numbers.map(|number| Number::new(round(number)))
        });
        let unnamed = |all: &[Option<Placed>]| -> Vec<_> {
            all.iter().map(|at| shown_at(*at, None)).collect()
        };
        let titles = placement.titles.iter();
        let titles = titles.map(|title| shown_at(Some(title.at), Some(&title.text)));
        case.assert_returns(&json!({
            "drawnCount": drawn_count(&styles),
            "styles": shown_styles.collect::<Vec<_>>(),
            "islands": unnamed(&placement.islands),
            "regions": unnamed(&placement.regions),
            "titles": titles.collect::<Vec<_>>(),
            "pointed": pointed.iter().map(|hover| json!({ "node": hover.node, "region": hover.region })).collect::<Vec<_>>(),
            "eases": eases.collect::<Vec<_>>(),
        }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pointer {
    x: f64,
    y: f64,
    container_width: f64,
    container_height: f64,
}

impl From<Pointer> for PointerPlace {
    fn from(pointer: Pointer) -> Self {
        Self {
            x: pointer.x,
            y: pointer.y,
            container_width: pointer.container_width,
            container_height: pointer.container_height,
        }
    }
}

#[test]
fn the_card_of_a_node() {
    for case in load("hover-card") {
        let node: KnowledgeGraphNode = case.argument(0);
        let cluster: Option<KnowledgeGraphCluster> = case.argument(1);
        let pointer = case.argument::<Pointer>(2).into();
        assert_drawn(&case, move || {
            rsx! { HoverCard { node: node.clone(), cluster: cluster.clone(), pointer } }
        });
    }
}

#[test]
fn the_card_of_a_region() {
    for case in load("region-hover-card") {
        let projection = Shared::new(KnowledgeGraphProjection {
            nodes: case.argument(0),
            ..load("canvas-frame")[0].argument::<Story>(0).projection
        });
        let cluster: Option<KnowledgeGraphCluster> = case.argument(1);
        let pointer = case.argument::<Pointer>(2).into();
        assert_drawn(&case, move || {
            rsx! {
                RegionHoverCard {
                    cluster: cluster.clone(),
                    projection: projection.clone(),
                    granularity: KnowledgeGraphGranularity::Balanced,
                    pointer,
                }
            }
        });
    }
}

#[test]
fn the_map_as_it_is_drawn_first() {
    for case in load("canvas") {
        let look: MapLook = case.argument(0);
        let projection = Shared::new(case.argument::<KnowledgeGraphProjection>(1));
        let color_mode = look.color_mode();
        let strengths = look.strengths().map(Shared::new);
        let highlighted = look.highlighted.clone().map(Shared::new);
        let ringed = look.ringed.clone().map(Shared::new);
        let islands = look.islands.clone().map(Shared::new);
        assert_drawn(&case, move || {
            rsx! {
                KnowledgeGraphCanvas {
                    projection: projection.clone(),
                    highlighted: highlighted.clone(),
                    selected_index: look.selected_index,
                    show_labels: look.show_labels,
                    show_titles: look.show_titles,
                    color_mode,
                    granularity: look.granularity,
                    chrome_insets: look.chrome_insets.map(Into::into).unwrap_or_default(),
                    strengths: strengths.clone(),
                    ringed: ringed.clone(),
                    islands: islands.clone(),
                }
            }
        });
    }
}

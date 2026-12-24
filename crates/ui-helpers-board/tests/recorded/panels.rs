use kangentic_port_fixtures::Case;
use kangentic_shared_types::{
    CommandTerminalPanelGeometry, CommandTerminalPanelPlaces, CommandTerminalPanelShape,
};
use kangentic_ui_helpers_board::command_terminal_panel::*;
use kangentic_ui_helpers_board::diff_scroll_memory::*;
use kangentic_ui_helpers_board::dnd_accessibility::*;
use kangentic_ui_helpers_board::folding_edge_drag::*;
use kangentic_ui_helpers_board::gpu_notice::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{cases, check};

fn size(value: &Value) -> PanelAreaSize {
    PanelAreaSize {
        width: value["width"].as_f64().unwrap(),
        height: value["height"].as_f64().unwrap(),
    }
}

#[test]
fn command_terminal_panel() {
    check("command-terminal-panel-shape", |case| {
        command_terminal_panel_shape(case.argument(0))
    });
    check("read-panel-places", |case| read_panel_places(&case.argument(0)));
    // The original gives these back as they were saved. Read as the type they claim, they are the same.
    for case in cases("read-panel-places-without-maximized") {
        let saved: Value = case.argument(0);
        case.assert_returns(&saved);
        let places = read_panel_places(&saved);
        assert_eq!(places.len(), 1);
        assert!(!places[0].maximized);
    }
    check("grow-place-around-center", |case| {
        grow_place_around_center(
            &case.argument(0),
            size(&case.argument(1)),
            size(&case.argument(2)),
        )
    });
    check("resolve-panel-place", |case| {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Input {
            places: CommandTerminalPanelPlaces,
            legacy: Option<CommandTerminalPanelGeometry>,
            shape: CommandTerminalPanelShape,
            area: Value,
            min_size: Value,
            default_geometry: CommandTerminalPanelGeometry,
        }
        let input: Input = case.argument(0);
        resolve_panel_place(&PanelPlaceInput {
            places: &input.places,
            legacy: input.legacy.as_ref(),
            shape: input.shape,
            area: size(&input.area),
            min_size: size(&input.min_size),
            default_geometry: &input.default_geometry,
        })
    });
}

fn numbers<const COUNT: usize>(case: &Case) -> [f64; COUNT] {
    std::array::from_fn(|index| {
        let raw = case.raw_argument(index).unwrap();
        raw.as_f64()
            .unwrap_or_else(|| raw["value"].as_str().unwrap().parse().unwrap())
    })
}

#[test]
fn diff_scroll() {
    check("make-diff-scroll-key", |case| {
        make_diff_scroll_key(&case.argument::<String>(0), &case.argument::<String>(1))
    });
    check("diff-scroll-memory", |case| {
        let memory = DiffScrollMemory::default();
        for (key, position) in case.argument::<Vec<(String, DiffScrollPosition)>>(0) {
            memory.save(&key, position);
        }
        memory.saved(&case.argument::<String>(1))
    });
    check("clamp-diff-scroll-top", |case| {
        let [scroll_top, scroll_height, viewport_height] = numbers(case);
        clamp_diff_scroll_top(scroll_top, scroll_height, viewport_height)
    });
    check("resolve-diff-scroll-action", |case| {
        let changes: Option<Vec<Value>> = case.argument(1);
        let starts: Option<Vec<u32>> = changes.map(|changes| {
            changes
                .iter()
                .map(|change| u32::try_from(change["modifiedStartLineNumber"].as_u64().unwrap()).unwrap())
                .collect()
        });
        resolve_diff_scroll_action(case.argument(0), starts.as_deref())
    });
}

#[test]
fn folding_edge() {
    check("resolve-folding-edge-drag", |case| {
        resolve_folding_edge_drag(case.argument(0))
    });
}

#[test]
fn gpu_notice() {
    check("resolve-gpu-notice", |case| {
        resolve_gpu_notice(case.argument::<Option<_>>(0).as_ref())
    });
}

#[test]
fn drag_texts() {
    check("drag-announcements", |case| {
        let sortable: Option<Value> = case.argument(0);
        let over = case.argument::<bool>(1).then(|| {
            sortable
                .and_then(|sortable| {
                    Some(DragOver::ListItem {
                        // -1 is what the drag library gives for an item it has not placed.
                        index: usize::try_from(sortable["index"].as_i64()?).ok()?,
                        total: sortable["items"].as_array()?.len(),
                    })
                })
                .unwrap_or(DragOver::Area)
        });
        [
            drag_started_text(),
            drag_moved_text(over),
            drag_dropped_text(over),
            drag_cancelled_text(),
        ]
    });
    check("drag-attributes", |_| {
        json!([
            drag_instructions(),
            sortable_role_description(),
            DRAG_START_DISTANCE_PX
        ])
    });
}

//! The windows that open on their own. Where they go is compared with recordings of the original, and the
//! manager is taken through the cases of `pop-out-window-manager.test.ts`.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod desk;
mod opening;
mod warm;

use kangentic_agents_antigravity_qwen::pop_out::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::pop_out::WindowSize;
use kangentic_shared_types::{Number, PopOutChangesFileParams, PopOutDescriptor, PopOutTaskParams};
use serde_json::{Value, json};

use desk::rect;

/// One file's diff of task 1.
fn file(path: &str) -> PopOutDescriptor {
    PopOutDescriptor::ChangesFile(file_params(path))
}

fn file_params(path: &str) -> PopOutChangesFileParams {
    let params = json!({
        "taskId": "task-1", "projectId": "project-1", "filePath": path, "projectPath": "C:\\Users\\dev\\repo",
        "baseBranch": "main", "status": "M", "binary": false, "taskDisplayId": 1, "taskTitle": "Sample task",
    });
    serde_json::from_value(params).unwrap()
}

fn of_task(project_id: &str, task_id: &str) -> PopOutTaskParams {
    PopOutTaskParams {
        task_id: task_id.to_owned(),
        project_id: project_id.to_owned(),
    }
}

fn browser(project_id: &str, task_id: &str) -> PopOutDescriptor {
    PopOutDescriptor::Browser(of_task(project_id, task_id))
}

fn read_rect(value: &Value) -> Rect {
    let [x, y, width, height] = ["x", "y", "width", "height"].map(|name| value[name].as_f64().unwrap());
    rect(x, y, width, height)
}

fn written(rect: Rect) -> Value {
    let [x, y, width, height] = [rect.x, rect.y, rect.width, rect.height].map(Number::new);
    json!({ "x": x, "y": y, "width": width, "height": height })
}

#[test]
fn cascades_as_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "pop-out-cascade") {
        let [base, area] = [0, 2].map(|index| read_rect(&case.argument(index)));
        // No caller counts below zero, and the original takes that for none.
        let count = u32::try_from(case.argument::<i64>(1)).unwrap_or(0);
        let (x, y) = cascade_pop_out_position(base, count, area);
        case.assert_returns(&json!({ "x": Number::new(x), "y": Number::new(y) }));
    }
}

#[test]
fn chooses_the_display_the_original_does() {
    let size = |case: &Case, index| {
        let size: Value = case.argument(index);
        let [width, height] =
            ["width", "height"].map(|name| u32::try_from(size[name].as_u64().unwrap()).unwrap());
        WindowSize { width, height }
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), "pop-out-placement") {
        let displays: Vec<Value> = case.argument(0);
        let displays = displays.iter().map(|display| Display {
            bounds: read_rect(&display["bounds"]),
            work_area: read_rect(&display["workArea"]),
        });
        let placement = choose_pop_out_placement(PlacementInput {
            displays: &displays.collect::<Vec<_>>(),
            opener: read_rect(&case.argument(1)),
            saved: case.argument::<Option<Value>>(2).as_ref().map(read_rect),
            default_size: size(&case, 3),
            min_size: size(&case, 4),
        });
        let placement = placement.map(|placement| {
            json!({ "normalBounds": written(placement.normal_bounds), "workArea": written(placement.work_area) })
        });
        case.assert_returns(&placement);
    }
}

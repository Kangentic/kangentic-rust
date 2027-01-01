//! What waits for the end of a drag, and what the Knowledge Graph's computers can do.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kangentic_shared_types::{SessionEvent, SessionUsage};
use kangentic_ui_hooks::knowledge_graph_support::{Computer, knowledge_graph_unavailable_tag};
use kangentic_ui_hooks::session_update_coalescer::ReloadKey;
use kangentic_ui_stores::Subscription;
use serde_json::{Value, json};

use crate::check;
use crate::play::{FakeWindow, maybe_text, play, read};
use crate::updates::updates_of;

fn usage(tokens: &Value) -> SessionUsage {
    read(&json!({
        "contextWindow": {
            "usedPercentage": 0, "usedTokens": tokens, "cacheTokens": 0,
            "totalInputTokens": 0, "totalOutputTokens": 0, "contextWindowSize": 0,
        },
        "cost": { "totalCostUsd": 0, "totalDurationMs": 0 },
        "model": { "id": "m", "displayName": "M" },
    }))
}

fn event(time: &Value) -> SessionEvent {
    read(&json!({ "ts": time, "type": "tool_start" }))
}

fn reload_key(key: &Value) -> ReloadKey {
    match key.as_str().unwrap() {
        "board" => ReloadKey::Board,
        "backlog" => ReloadKey::Backlog,
        "config" => ReloadKey::Config,
        _ => ReloadKey::ApplyConfig,
    }
}

fn reload(window: &Rc<FakeWindow>, name: &Value) -> impl FnOnce() + 'static {
    let (window, name) = (Rc::clone(window), name.clone());
    move || window.note(json!(["reload", name]))
}

#[test]
fn holds_back_what_disturbs_a_drag() {
    check("session-updates", |case| {
        let window = Rc::new(FakeWindow::default());
        let updates = updates_of(&window);
        let stops: Rc<RefCell<HashMap<String, Subscription>>> = Rc::default();
        let stop = |stops: &RefCell<HashMap<String, Subscription>>, name: &str| {
            let stopped = stops.borrow_mut().remove(name);
            drop(stopped);
        };
        let take = |kind: &Value, session_id: &Value, value: &Value| {
            let session_id = session_id.as_str().unwrap();
            if kind == "usage" {
                updates.enqueue_usage(session_id, usage(value));
            } else {
                updates.enqueue_event(session_id, event(value));
            }
        };
        json!(play(
            &window,
            &case.argument::<Vec<_>>(0),
            |name, values| match name {
                "usage" | "event" => take(&json!(name), &values[0], &values[1]),
                "together" => {
                    values
                        .iter()
                        .for_each(|update| take(&update[0], &update[1], &update[2]));
                    window.note(json!(["taken"]));
                }
                "reload" =>
                    updates.enqueue_reload(reload_key(&values[0]), reload(&window, &values[1])),
                "reload that drags" => {
                    let (again, drags) = (updates.clone(), reload(&window, &json!("drags")));
                    let late = reload(&window, &json!("late"));
                    updates.enqueue_reload(reload_key(&values[0]), move || {
                        drags();
                        again.begin_board_drag();
                        again.enqueue_reload(ReloadKey::Board, late);
                    });
                }
                "begin" => updates.begin_board_drag(),
                "end" => updates.end_board_drag(),
                "begin with usage" => {
                    take(&json!("usage"), &values[0], &values[1]);
                    updates.begin_board_drag();
                    updates.end_board_drag();
                    window.note(json!(["over"]));
                }
                "blur" => window.blur(),
                "active" => window.note(json!(["active", updates.is_board_drag_active()])),
                "listen" => {
                    let name = values[0].as_str().unwrap().to_owned();
                    let stops_too = values.get(1).and_then(maybe_text);
                    let (window, stops_later, asked) =
                        (Rc::clone(&window), Rc::clone(&stops), updates.clone());
                    let told = name.clone();
                    let listening = updates.on_board_drag_end(move || {
                        window.note(json!(["drag ended", told, asked.is_board_drag_active()]));
                        if let Some(other) = &stops_too {
                            stop(&stops_later, other);
                        }
                    });
                    stops.borrow_mut().insert(name, listening);
                }
                "stop" => stop(&stops, values[0].as_str().unwrap()),
                other => unreachable!("no step {other}"),
            }
        ))
    });
}

#[test]
fn knows_where_the_local_model_runs() {
    check("knowledge-graph-support", |case| {
        let computer = Computer {
            platform: case.argument(0),
            arch: case.argument(1),
        };
        let config: Option<kangentic_shared_types::AppConfigKnowledgeGraph> = case.argument(2);
        (
            computer.knowledge_graph_supported(),
            computer.knowledge_graph_on(config.as_ref()),
            knowledge_graph_unavailable_tag(),
            computer.knowledge_graph_unsupported_line(),
        )
    });
}

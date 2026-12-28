//! The board with a column that runs one agent at a time, as `tests/ui/column-run-order.spec.ts` has it, and
//! buttons that change its sessions as the app's core would.

use dioxus::prelude::*;
use kangentic_shared_types::{OrUnknown, SessionStatus, SuspendedBy};
use kangentic_ui_board::board_page::use_board_page;
use serde_json::{Value, json};

const LIMITED_LANE: &str = "lane-contoso-web-executing";
const OPEN_LANE: &str = "lane-contoso-web-planning";

/// The cards of the limited column by their place. The running one is third, so a column drawn by place alone
/// is wrong at first sight.
const LIMITED: [(&str, Option<&str>); 5] = [
    ("task-cw-vite8", Some("queued")),
    ("task-cw-integration", Some("queued")),
    ("task-cw-rate-limit", Some("running")),
    ("task-cw-empty-states", Some("suspended")),
    ("task-cw-auth", None),
];
const OPEN: [&str; 3] = [
    "task-cw-websocket",
    "task-cw-middleware",
    "task-cw-api-client",
];

/// Puts the cards of the board's own data in those two columns.
pub fn fill(data: &mut Value) {
    let rows = |data: &mut Value, part: &str, list: &str, change: &dyn Fn(&mut Value)| {
        let list = data[part][list].as_array_mut();
        list.into_iter().flatten().for_each(change);
    };
    rows(data, "board", "swimlanes", &|lane| {
        if lane["id"] == LIMITED_LANE {
            lane["max_agents"] = json!(1);
        }
    });
    rows(data, "board", "tasks", &|task| {
        let limited = LIMITED.iter().position(|(id, _)| task["id"] == *id);
        let open = OPEN.iter().position(|id| task["id"] == *id);
        for (lane, position) in [(LIMITED_LANE, limited), (OPEN_LANE, open)] {
            if let Some(position) = position {
                task["swimlane_id"] = json!(lane);
                task["position"] = json!(position);
            }
        }
    });
    rows(data, "session", "sessions", &|session| {
        let known = LIMITED.iter().find(|(id, _)| session["taskId"] == *id);
        if let Some((_, Some(status))) = known {
            session["status"] = json!(status);
            if *status == "suspended" {
                session["suspendedBy"] = json!("user");
            }
        }
    });
    data["config"]["config"]["cardDensity"] = json!("compact");
}

#[component]
pub fn Pushes() -> Element {
    let page = use_board_page();
    let pushes = LIMITED.iter().filter(|(_, status)| status.is_some());
    let states = [
        ("running", SessionStatus::Running),
        ("queued", SessionStatus::Queued),
        ("suspended", SessionStatus::Suspended),
        ("exited", SessionStatus::Exited),
    ];
    rsx! {
        div { class: "fixed text-xs text-fg-muted", left: "344px", top: "600px",
            for (task_id, _) in pushes {
                div { key: "{task_id}", class: "flex gap-2",
                    "{task_id}"
                    for (name, status) in states {
                        button {
                            key: "{name}",
                            r#type: "button",
                            "data-push": "{task_id}:{name}",
                            onmousedown: {
                                let page = page.clone();
                                move |_| {
                                    let id = task_id.replacen("task-", "sess-", 1);
                                    let by = (status == SessionStatus::Suspended).then_some(SuspendedBy::User);
                                    page.session_replica.update_session(&id, |session| {
                                        session.status = status;
                                        session.suspended_by = by.map(|by| Some(OrUnknown::Known(by)));
                                    });
                                }
                            },
                            "{name}"
                        }
                    }
                }
            }
        }
    }
}

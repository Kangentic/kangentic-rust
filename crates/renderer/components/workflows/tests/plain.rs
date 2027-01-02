//! The plain functions beside what the original answers. `fixtures/record.ts` has the inputs.

#[expect(
    clippy::expect_used,
    reason = "markup that does not close fails its test"
)]
#[path = "../../common/tests/pieces/mod.rs"]
mod pieces;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use dioxus::prelude::*;
use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{
    AppConfigCardDensity, Number, OrUnknown, SessionStatus, SuspendedBy, UpdateStatus,
    WorkflowBoardEnds, WorkflowDetail, WorkflowRouteStep, WorkflowSummary, WorkflowTaskPlace,
    WorkflowViewLink, WorkflowViewTask,
};
use kangentic_ui_board::activity::activity_line::{ActivityLineMark, ActivityLineTone};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores::workflows_page::WorkflowOrigin;
use kangentic_ui_workflows::canvas::canvas_arrange::{arrange_change, arrange_start};
use kangentic_ui_workflows::canvas::canvas_card_heights::{
    estimated_card_height, with_measured_heights,
};
use kangentic_ui_workflows::canvas::workflow_canvas_card::planned_as_task;
use kangentic_ui_workflows::canvas::workflow_graph as graph;
use kangentic_ui_workflows::canvas::workflow_layout::{
    LaidOutEdge, LayoutTask, Point, edge_id, layout_workflow, smooth_path, transitive_reduction,
};
use kangentic_ui_workflows::detail::workflow_agent_pane::workflow_agent_pane_width;
use kangentic_ui_workflows::detail::workflow_breadcrumb::{
    BREADCRUMB_STEP_COUNT, FirstCrumbInput, breadcrumb_name_room, breadcrumb_step_attributes,
    first_crumb_back_target, page_back_target, resolve_first_crumb,
};
use kangentic_ui_workflows::detail::workflow_inspector::matches_find;
use kangentic_ui_workflows::progress::plan_step_wait::{
    controlling_plan_step, plan_step_wait, wait_marker,
};
use kangentic_ui_workflows::progress::workflow_live_tasks::{
    TaskSession, WorkflowTaskSession, workflow_live_state,
};
use kangentic_ui_workflows::progress::workflow_progress::{ProgressCounts, progress_shape};
use kangentic_ui_workflows::progress::workflow_run_span::{
    is_run_span_counting, row_clock, run_span_ms, shown_pause_at,
};
use kangentic_ui_workflows::progress::workflow_strip::{CurrentStepStyle, WorkflowStepTrack};
use kangentic_ui_workflows::progress::workflow_track::track_stops;
use kangentic_ui_workflows::updates::release_notes_sections::{
    parse_release_sections, release_section_counts, section_key_for_heading,
};
use kangentic_ui_workflows::updates::update_state::update_state_tip;
use kangentic_ui_workflows::workflow_aria_labels::{moved_text, node_description, port_label};
use kangentic_ui_workflows::workflow_text::{
    counts_line, progress_bar_title, progress_text, tasks_text,
};
use serde::Deserialize;
use serde_json::{Value, json};

const NOW: f64 = 1_796_533_200_000.0;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn keys(tasks: &[&WorkflowViewTask]) -> Vec<String> {
    tasks.iter().map(|task| task.key.clone()).collect()
}

fn keyed(names: &[&str]) -> HashSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// Somebody can write any number into the settings file by hand.
#[test]
fn the_agent_pane_keeps_a_width_it_can_be_read_in() {
    let usual = [None, Some(f64::NAN), Some(f64::INFINITY)].map(workflow_agent_pane_width);
    assert_eq!(usual, [560.0; 3]);
    let wide = [2000.0, 961.0, 960.0].map(|stored| workflow_agent_pane_width(Some(stored)));
    assert_eq!(wide, [960.0; 3]);
    let narrow = [360.0, 359.0, 0.0].map(|stored| workflow_agent_pane_width(Some(stored)));
    assert_eq!(narrow, [360.0; 3]);
    assert_eq!(workflow_agent_pane_width(Some(612.6)), 613.0);
}

#[test]
fn a_workflow_says_what_its_tasks_can_do() {
    for case in cases("workflow-graph")
        .into_iter()
        .chain(cases("newer/workflow-graph-on-boards"))
    {
        let detail: WorkflowDetail = case.argument(0);
        let tasks: Vec<Value> = detail
            .tasks
            .iter()
            .map(|task| {
                let waiting = graph::waiting_of(&detail, task);
                let steps = 0..task.steps.len();
                json!({
                    "label": graph::task_label(task),
                    "doneColor": graph::other_board_done_color(&detail, task),
                    "pending": keys(&graph::pending_blockers(&detail, &task.key)),
                    "waiting": waiting.map(|waiting| json!({ "label": waiting.label, "paused": waiting.paused })),
                    "canWait": graph::can_wait(task),
                    "canBlock": graph::can_block(task),
                    "addBlocker": graph::add_blocker_refusal(task),
                    "remove": graph::remove_refusal(task),
                    "reached": graph::reached_step_count(task),
                    "steps": steps.map(|index| graph::step_refusal(task, index)).collect::<Vec<_>>(),
                    "candidates": keys(&graph::blocker_candidates(&detail, &task.key)),
                })
            })
            .collect();
        let mut all: Vec<&str> = detail.tasks.iter().map(|task| task.key.as_str()).collect();
        all.push("gone");
        let pairs = all
            .iter()
            .flat_map(|blocker| all.iter().map(move |blocked| (*blocker, *blocked)));
        let pairs = pairs.map(|(blocker, blocked)| {
            json!({
                "link": graph::link_refusal(&detail, blocker, blocked),
                "unlink": graph::unlink_refusal(&detail, blocker, blocked),
                "loops": graph::would_loop(&detail, blocker, blocked),
            })
        });
        let order = graph::run_order(&detail);
        case.assert_returns(&json!({
            "tasks": tasks,
            "pairs": pairs.collect::<Vec<_>>(),
            "order": order.iter().map(|group| keys(group)).collect::<Vec<_>>(),
            "first": graph::first_in_run_order(&detail, None),
            "firstOfSome": graph::first_in_run_order(&detail, Some(&keyed(&["d", "z", "c"]))),
            "firstOfNone": graph::first_in_run_order(&detail, Some(&HashSet::new())),
        }));
    }
}

#[test]
fn a_task_is_named_by_its_project_and_its_board() {
    for case in cases("newer/place-names") {
        let (project, board): (Option<String>, Option<String>) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&graph::place_name(project.as_deref(), board.as_deref()));
    }
    for case in cases("newer/task-places") {
        let detail: WorkflowDetail = case.argument(0);
        let places = detail.tasks.iter().map(|task| {
            let board = graph::task_board_name(&detail, task);
            json!([graph::task_place_name(&detail, task), board])
        });
        case.assert_returns(&places.collect::<Vec<_>>());
    }
}

#[test]
fn inside_one_project_a_board_goes_by_its_own_name() {
    let read = |index: usize| -> WorkflowDetail { cases("newer/task-places")[index].argument(0) };
    let places = |detail: &WorkflowDetail| -> Vec<Option<String>> {
        let tasks = detail.tasks.iter();
        tasks
            .map(|task| graph::place_in_workflow(detail, task))
            .collect()
    };
    // With a task of another project.
    let over_projects = read(0);
    assert!(graph::is_across_projects(&over_projects) && graph::is_across_boards(&over_projects));
    assert_eq!(
        places(&over_projects)[0].as_deref(),
        Some("kangentic > Default")
    );
    let mut in_one = over_projects.clone();
    in_one.tasks.retain(|task| task.project_id == "p");
    assert!(!graph::is_across_projects(&in_one) && graph::is_across_boards(&in_one));
    assert_eq!(places(&in_one)[0].as_deref(), Some("Default"));
    // A project with one board says nothing of it.
    let mut on_one_board = read(1);
    on_one_board.tasks.retain(|task| task.project_id == "p");
    assert!(!graph::is_across_boards(&on_one_board));
    assert!(places(&on_one_board).iter().all(Option::is_none));
}

#[test]
fn a_slot_has_its_color() {
    for case in cases("workflow-color") {
        case.assert_returns(&graph::workflow_color(case.argument::<Number>(0)));
    }
}

#[test]
fn a_step_is_switched_on_and_off() {
    for case in cases("toggled-route") {
        let steps: Vec<WorkflowRouteStep> = case.argument(0);
        let toggled = graph::toggled_route(&steps, &case.argument::<String>(1));
        case.assert_returns(&match toggled {
            Ok(columns) => json!({ "columns": columns }),
            Err(refusal) => json!({ "refusal": refusal }),
        });
    }
}

#[test]
fn a_plan_step_says_who_it_waits_for() {
    for case in cases("plan-step-wait") {
        let task: WorkflowViewTask = case.argument(0);
        let held: bool = case.argument(1);
        let steps = task.steps.iter().map(|step| {
            let wait = plan_step_wait(&task, step, held);
            json!({
                "wait": &wait,
                "marker": wait_marker(step, Some(&wait)).as_str(),
                "plain": wait_marker(step, None).as_str(),
            })
        });
        case.assert_returns(&json!({
            "controlling": controlling_plan_step(&task).map(|step| &step.swimlane_id),
            "steps": steps.collect::<Vec<_>>(),
        }));
    }
}

#[test]
fn cards_stand_where_the_original_puts_them() {
    for case in cases("workflow-layout") {
        let tasks: Vec<LayoutTask> = case.argument(0);
        let links: Vec<WorkflowViewLink> = case.argument(1);
        case.assert_returns(&layout_workflow(&tasks, &links));
    }
}

#[test]
fn a_link_that_another_way_says_is_not_drawn() {
    for case in cases("transitive-reduction") {
        case.assert_returns(&transitive_reduction(
            &case.argument::<Vec<String>>(0),
            &case.argument::<Vec<WorkflowViewLink>>(1),
        ));
    }
}

#[test]
fn a_line_bends_as_in_the_original() {
    for case in cases("smooth-path") {
        let points: Vec<Point> = case.argument(0);
        let inset: Option<f64> = case.argument(1);
        case.assert_returns(&smooth_path(&points, inset.unwrap_or(0.0)));
    }
}

fn line(blocker: &str, blocked: &str, waypoints: &[(f64, f64)]) -> LaidOutEdge {
    LaidOutEdge {
        id: edge_id(blocker, blocked),
        blocker_key: blocker.to_owned(),
        blocked_key: blocked.to_owned(),
        waypoints: waypoints.iter().map(|&(x, y)| Point { x, y }).collect(),
    }
}

#[test]
fn auto_layout_knows_what_moves() {
    let start = [("a", 0.0, 0.0), ("b", 352.0, 10.5), ("c", 704.0, 0.0)]
        .map(|(key, x, y)| (key, Point { x, y }));
    let before = [
        line("a", "b", &[]),
        line("b", "c", &[]),
        line("a", "c", &[(352.0, 6.0), (608.0, 6.0)]),
    ];
    let start = arrange_start(start, &before);
    for case in cases("canvas-arrange") {
        let places: Vec<(String, Point)> = case.argument(0);
        let edges: Vec<LaidOutEdge> = case.argument(1);
        let places = places.iter().map(|(key, place)| (key.as_str(), *place));
        let change = arrange_change(&start, places, &edges).map(|change| {
            let sorted = |keys: HashSet<String>| keys.into_iter().collect::<BTreeSet<_>>();
            json!({ "movedKeys": sorted(change.moved_keys), "hiddenEdgeIds": sorted(change.hidden_edge_ids) })
        });
        case.assert_returns(&change);
    }
}

#[test]
fn a_measured_height_replaces_the_guess() {
    for case in cases("canvas-card-heights") {
        let current: Vec<(String, f64)> = case.argument(0);
        let measured: Vec<(String, f64)> = case.argument(1);
        let current = Rc::new(current.into_iter().collect::<HashMap<_, _>>());
        let next = with_measured_heights(
            &current,
            measured.iter().map(|(key, height)| (key.as_str(), *height)),
        );
        case.assert_returns(&json!({ "same": Rc::ptr_eq(&next, &current), "heights": next.iter().collect::<BTreeMap<_, _>>() }));
    }
    let densities = [
        AppConfigCardDensity::Compact,
        AppConfigCardDensity::Default,
        AppConfigCardDensity::Comfortable,
    ];
    for case in cases("estimated-card-height") {
        let place: WorkflowTaskPlace = case.argument(0);
        case.assert_returns(&densities.map(|density| estimated_card_height(place, density)));
    }
}

#[test]
fn the_path_starts_where_the_person_came_from() {
    for case in cases("first-crumb") {
        let crumb = resolve_first_crumb(&case.argument::<FirstCrumbInput>(0));
        let back = crumb.as_ref().map(first_crumb_back_target);
        case.assert_returns(&json!({ "crumb": crumb, "back": back }));
    }
    for case in cases("page-back-target") {
        let origin: Option<WorkflowOrigin> = case.argument(0);
        let target = page_back_target(origin.as_ref(), case.argument(1), |id| id == "q");
        case.assert_returns(&target);
    }
    for case in cases("breadcrumb-steps") {
        let steps = (0..BREADCRUMB_STEP_COUNT).map(|step| {
            let set = breadcrumb_step_attributes(step)
                .into_iter()
                .filter_map(|(name, value)| Some((name.to_owned(), json!(value?))));
            Value::Object(set.collect())
        });
        let room = [0.0, 119.5, 120.0, 400.0].map(breadcrumb_name_room);
        case.assert_returns(&json!({ "room": room, "steps": steps.collect::<Vec<_>>() }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedSession {
    status: SessionStatus,
    suspended_by: Option<OrUnknown<SuspendedBy>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedTask {
    task_id: String,
    display_id: Number,
    session: Option<RecordedSession>,
    activity: Option<kangentic_shared_types::ActivityState>,
    reason: Option<kangentic_shared_types::ActivityReason>,
    reason_started_at: Option<f64>,
    reason_settled: bool,
}

#[test]
fn live_tasks_come_with_the_longest_wait_first() {
    let time = LocalTime {
        now: NOW,
        zone: TimeZone::UTC,
        locale: Locale::En,
    };
    for case in cases("live-state") {
        let tasks: Vec<RecordedTask> = case.argument(2);
        let tasks = tasks.into_iter().map(|task| WorkflowTaskSession {
            task_id: task.task_id,
            display_id: task.display_id,
            session: task.session.map(|session| TaskSession {
                status: session.status,
                suspended_by: session.suspended_by,
            }),
            activity: task.activity,
            reason: task.reason,
            reason_started_at: task.reason_started_at,
            reason_settled: task.reason_settled,
        });
        let state = workflow_live_state(
            case.argument(0),
            case.argument(1),
            &tasks.collect::<Vec<_>>(),
            &time,
        );
        let live = state.live.iter().map(|task| {
            let line = &task.line;
            json!({
                "taskId": task.task_id,
                "displayId": task.display_id,
                "line": {
                    "state": line.state.as_str(),
                    "tone": match line.tone {
                        ActivityLineTone::Attention => "attention",
                        ActivityLineTone::Working => "working",
                        ActivityLineTone::Faint => "faint",
                    },
                    "mark": match line.mark {
                        ActivityLineMark::Finished => "finished",
                        ActivityLineMark::Mark(mark) => mark.as_str(),
                    },
                    "text": line.text,
                    "tipText": line.tip_text,
                    "waitSince": line.wait_since,
                },
            })
        });
        case.assert_returns(&json!({ "counts": state.counts, "live": live.collect::<Vec<_>>() }));
    }
}

#[test]
fn progress_is_drawn_in_dots_or_stretches() {
    for case in cases("progress-shape") {
        case.assert_returns(&progress_shape(&case.argument::<ProgressCounts>(0)));
    }
}

#[test]
fn the_clock_of_a_workflow_stops_when_nothing_works() {
    for case in cases("run-span") {
        let summary: WorkflowSummary = case.argument(0);
        case.assert_returns(&json!({
            "pausedAt": shown_pause_at(&summary),
            "span": run_span_ms(&summary, NOW, &TimeZone::UTC),
            "counting": is_run_span_counting(&summary),
            "clock": row_clock(&summary, NOW),
        }));
    }
}

#[test]
fn counts_read_as_in_the_original() {
    for case in cases("workflow-text") {
        let summary: WorkflowSummary = case.argument(0);
        let line = counts_line(&summary);
        let text = progress_text(summary.done_count, summary.task_count);
        case.assert_returns(&json!({
            "tasks": tasks_text(summary.task_count),
            "line": &line,
            "text": &text,
            "title": progress_bar_title(&text, &line),
        }));
    }
}

#[test]
fn a_track_goes_from_to_do_to_done() {
    for case in cases("track-stops") {
        let steps: Vec<WorkflowRouteStep> = case.argument(0);
        let ends: Option<WorkflowBoardEnds> = case.argument(1);
        case.assert_returns(&track_stops(&steps, ends.as_ref(), case.argument(2)));
    }
}

#[test]
fn a_card_of_the_board_shows_its_step_as_a_bar() {
    for case in cases("step-track-bar") {
        let steps: Rc<Vec<WorkflowRouteStep>> = Rc::new(case.argument(0));
        let ends: Option<Rc<WorkflowBoardEnds>> =
            case.argument::<Option<WorkflowBoardEnds>>(1).map(Rc::new);
        let place: WorkflowTaskPlace = case.argument(2);
        let html = dioxus_ssr::render_element(rsx! {
            WorkflowStepTrack { steps, ends, place, current_step: CurrentStepStyle::Bar }
        });
        // A style that is not there is written with no value here. A page drops it.
        let html = html.replace("box-shadow:;", "").replace("opacity:;", "");
        case.assert_returns(&pieces::pieces(&html));
    }
}

#[test]
fn a_planned_task_is_drawn_as_a_task_with_nothing_done() {
    for case in cases("planned-as-task") {
        case.assert_returns(&planned_as_task(&case.argument::<WorkflowViewTask>(0)));
    }
}

#[test]
fn a_find_matches_a_title_or_the_start_of_a_number() {
    for case in cases("matches-find") {
        let (query, title): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&matches_find(&query, &title, case.argument(2)));
    }
}

#[test]
fn the_cloud_says_what_the_updater_does() {
    for case in cases("update-state-tip") {
        case.assert_returns(&update_state_tip(&case.argument::<UpdateStatus>(0)));
    }
}

#[test]
fn a_screen_reader_hears_the_same() {
    for case in cases("aria-labels") {
        let moved = ["left", "right", "up", "down", ""]
            .map(|direction| moved_text(direction, 1234.0, -7.0));
        case.assert_returns(&json!({
            "on": node_description(false),
            "off": node_description(true),
            "port": port_label(),
            "moved": moved,
        }));
    }
}

#[test]
fn release_notes_fall_into_sections() {
    for case in cases("section-key") {
        case.assert_returns(&section_key_for_heading(&case.argument::<String>(0)));
    }
    for case in cases("release-sections") {
        let sections = parse_release_sections(&case.argument::<String>(0));
        let counts = release_section_counts(&sections);
        case.assert_returns(&json!({ "sections": sections, "counts": counts }));
    }
}

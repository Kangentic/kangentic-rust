//! The helpers that only work something out: which words, which color, which row.

use indexmap::IndexMap;
use kangentic_shared_types::{
    ActivityReason, AgentUsageWindowShape, Project, RateLimitWindow, Session, SessionDisplayState,
    SwimlaneRole,
};
use kangentic_ui_utils_text::idle_toast::{IdleToastInput, ends_own_call_turn, resolve_idle_toast};
use kangentic_ui_utils_text::motion_reduced::motion_reduced;
use kangentic_ui_utils_text::next_project::next_project_to_open;
use kangentic_ui_utils_text::panel_sessions::{PanelSessionsInput, derive_panel_sessions};
use kangentic_ui_utils_text::pill_provenance::{
    PillSources, resolve_effort_display, resolve_model_display,
};
use kangentic_ui_utils_text::progress_color::progress_color;
use kangentic_ui_utils_text::push_to_talk_buttons::{
    push_to_talk_combo, push_to_talk_mouse_buttons,
};
use kangentic_ui_utils_text::rate_limit_window::{
    RateLimitSnapshot, account_usage_lines, live_rate_limit_windows, merge_rate_limit_snapshot,
    rate_limit_window_label, rate_limit_windows_for_account, rate_limit_windows_for_agent,
    rate_limit_windows_shortest_first, session_rate_limit_agent, window_elapsed_percentage,
};
use kangentic_ui_utils_text::readable_text::{prefers_dark_text, readable_text_on};
use kangentic_ui_utils_text::run_order_slide::slide_offsets;
use kangentic_ui_utils_text::send_to_backlog_confirm::send_to_backlog_asks_first;
use kangentic_ui_utils_text::session_toggle::session_toggle_row_for;
use kangentic_ui_utils_text::shell_display_name::shell_display_name;
use kangentic_ui_utils_text::slugify::slugify;
use kangentic_ui_utils_text::task_automations::offers_automations_switch;
use kangentic_ui_utils_text::template_vars::{
    SHORTCUT_TEMPLATE_VARS, TemplateVariableOption, resolve_shortcut_command,
};
use kangentic_ui_utils_text::worktree_placement::{
    BranchHintInput, HintPart, WorktreeBlocker, WorktreeProbe, compute_branch_hint,
    resolve_worktree_blocker,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::cases;
use crate::samples::{project, session, task, wait_kind};

fn read<Answer: DeserializeOwned>(value: &Value) -> Answer {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn says_that_an_agent_waits() {
    for case in cases("idle-toast") {
        let input: Value = case.argument(0);
        let reason: Option<ActivityReason> = read(&input["reason"]);
        let is = |name: &str| input[name] == true;
        let input = IdleToastInput {
            state: read(&input["state"]),
            previous_state: read(&input["previousState"]),
            enabled: is("enabled"),
            is_current_project: is("isCurrentProject"),
            transient: is("transient"),
            owned_by_detail_surface: is("ownedByDetailSurface"),
            task_title: input["taskTitle"].as_str(),
            session_id_short: input["sessionIdShort"].as_str().unwrap(),
            ends_own_call: is("endsOwnCall"),
            reason: reason.as_ref(),
            in_running_workflow: is("inRunningWorkflow"),
        };
        case.assert_returns(&resolve_idle_toast(&input, wait_kind));
    }
    for case in cases("ends-own-call-turn") {
        let reason: Option<ActivityReason> = case.argument(0);
        case.assert_returns(&ends_own_call_turn(reason.as_ref()));
    }
}

#[test]
fn leaves_animations_out() {
    for case in cases("motion-reduced") {
        case.assert_returns(&motion_reduced(case.argument(0), || case.argument(1)));
    }
}

#[test]
fn picks_the_next_project() {
    for case in cases("next-project") {
        let projects: Vec<Value> = case.argument(0);
        let projects: Vec<Project> = projects.iter().map(project).collect();
        let gone: Option<String> = case.argument(1);
        let next = next_project_to_open(&projects, gone.as_deref());
        case.assert_returns(&next.map(|project| &project.id));
    }
}

#[test]
fn shows_each_session_in_one_place() {
    for case in cases("panel-sessions") {
        let input: Value = case.argument(0);
        let sessions: Vec<Session> = input["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(session)
            .collect();
        let ids = |name: &str| read::<Vec<String>>(&input[name]);
        let panel = derive_panel_sessions(&PanelSessionsInput {
            sessions: &sessions,
            current_project_id: input["currentProjectId"].as_str(),
            dialog_session_ids: &ids("dialogSessionIds"),
            remote_detail_task_ids: &ids("remoteDetailTaskIds"),
            mobile_terminal_streamed_session_ids: &ids("mobileTerminalStreamedSessionIds"),
        })
        .clone_ids();
        case.assert_returns(&panel);
    }
}

trait PanelIds {
    fn clone_ids(&self) -> Value;
}

impl PanelIds for kangentic_ui_utils_text::panel_sessions::PanelSessions<'_> {
    fn clone_ids(&self) -> Value {
        let ids = |sessions: &[&Session]| -> Vec<String> {
            sessions.iter().map(|session| session.id.clone()).collect()
        };
        json!({ "active": ids(&self.active), "owned": self.owned, "visible": ids(&self.visible) })
    }
}

#[test]
fn says_where_a_pill_comes_from() {
    let sources: fn(&[Option<String>; 4]) -> PillSources<'_> = |values| PillSources {
        live: values[0].as_deref(),
        task_override: values[1].as_deref(),
        swimlane_override: values[2].as_deref(),
        project_default: values[3].as_deref(),
    };
    for case in cases("pill-effort") {
        let values = [0, 1, 2, 3].map(|index| case.argument(index));
        case.assert_returns(&resolve_effort_display(&sources(&values)));
    }
    for case in cases("pill-model") {
        let values = [0, 1, 2, 3].map(|index| case.argument(index));
        case.assert_returns(&resolve_model_display(&sources(&values), case.argument(4)));
    }
}

#[test]
fn picks_colors() {
    for case in cases("progress-color") {
        case.assert_returns(&progress_color(case.argument(0)));
    }
    // A recording cannot hold a value that is no number. The original's own test says green.
    assert_eq!(progress_color(f64::NAN), "var(--kng-active)");
    for case in cases("readable-text") {
        let color: String = case.argument(0);
        case.assert_returns(&json!({
            "dark": prefers_dark_text(&color), "text": readable_text_on(&color),
        }));
    }
}

#[test]
fn knows_the_buttons_dictation_took() {
    for case in cases("push-to-talk-buttons") {
        let combo: String = case.argument(1);
        case.assert_returns(&push_to_talk_mouse_buttons(case.argument(0), &combo));
    }
    for case in cases("push-to-talk-combo") {
        let overrides: Option<IndexMap<String, String>> = case.argument(0);
        case.assert_returns(&push_to_talk_combo(overrides.as_ref()));
    }
}

#[test]
fn sorts_out_usage_windows() {
    for case in cases("rate-limit-label") {
        case.assert_returns(&rate_limit_window_label(&case.argument::<String>(0)));
    }
    for case in cases("rate-limit-live") {
        let windows: Vec<RateLimitWindow> = case.argument(0);
        case.assert_returns(&live_rate_limit_windows(&windows, case.argument(1)));
    }
    for case in cases("rate-limit-agent") {
        let (windows, agent): (Vec<RateLimitWindow>, Option<String>) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&rate_limit_windows_for_agent(&windows, agent.as_deref()));
    }
    for case in cases("rate-limit-account") {
        let (windows, account): (Vec<RateLimitWindow>, Option<String>) =
            (case.argument(0), case.argument(1));
        case.assert_returns(&rate_limit_windows_for_account(
            &windows,
            account.as_deref(),
        ));
    }
    for case in cases("rate-limit-session-agent") {
        let windows: Option<Vec<RateLimitWindow>> = case.argument(0);
        let fallback: Option<String> = case.argument(1);
        case.assert_returns(&session_rate_limit_agent(
            windows.as_deref(),
            fallback.as_deref(),
        ));
    }
    for case in cases("rate-limit-shortest-first") {
        let windows: Vec<RateLimitWindow> = case.argument(0);
        case.assert_returns(&rate_limit_windows_shortest_first(&windows));
    }
    for case in cases("rate-limit-elapsed") {
        let (resets_at, duration, now) = (case.argument(0), case.argument(1), case.argument(2));
        case.assert_returns(&window_elapsed_percentage(resets_at, duration, now));
    }
    for case in cases("rate-limit-lines") {
        let shapes: Vec<AgentUsageWindowShape> = case.argument(0);
        let windows: Vec<RateLimitWindow> = case.argument(1);
        let absent: Vec<String> = case.argument(3);
        case.assert_returns(&account_usage_lines(
            &shapes,
            &windows,
            case.argument(2),
            &absent,
        ));
    }
}

#[test]
fn joins_a_usage_report_with_what_is_known() {
    for case in cases("rate-limit-merge") {
        let current: Option<RateLimitSnapshot> = case.argument(0);
        let merged =
            merge_rate_limit_snapshot(current.as_ref(), &case.argument(1), case.argument(2));
        // A screen draws again for each `Some`, so one never stands for what is there already.
        assert!(merged.is_none() || merged != current);
        case.assert_returns(&merged.or(current));
    }
}

#[test]
fn slides_cards_to_their_new_place() {
    for case in cases("run-order-slide") {
        let (before, after): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        let heights: IndexMap<String, Option<f64>> = case.argument(2);
        let height_of = |id: &str| heights.get(id).copied().flatten();
        let offsets = slide_offsets(&before, &after, height_of, case.argument(3));
        case.assert_returns(&offsets);
    }
}

#[test]
fn decides_on_a_tasks_menu() {
    for case in cases("send-to-backlog") {
        let (session, worktree): (Value, Value) = (case.argument(0), case.argument(1));
        let task = task(&json!({ "session_id": session, "worktree_path": worktree }));
        case.assert_returns(&send_to_backlog_asks_first(&task, case.argument(2)));
    }
    for case in cases("session-toggle-row") {
        let kind: String = case.argument(0);
        let state: SessionDisplayState = read(&json!({
            "kind": kind, "label": "", "activity": "thinking", "usage": null, "exitCode": 0,
        }));
        let role: Option<SwimlaneRole> = case.argument(1);
        let task = task(&json!({ "archived_at": case.argument::<Value>(2) }));
        case.assert_returns(&session_toggle_row_for(&state, role, &task));
    }
    for case in cases("offers-automations-switch") {
        let task = task(&json!({ "automations_disabled": case.argument::<bool>(0) }));
        case.assert_returns(&offers_automations_switch(&task, case.argument(1)));
    }
}

#[test]
fn names_shells_and_branches() {
    for case in cases("shell-display-name") {
        let (path, platform): (Option<String>, String) = (case.argument(0), case.argument(2));
        case.assert_returns(&shell_display_name(
            path.as_deref(),
            case.argument(1),
            &platform,
        ));
    }
    for case in cases("slugify") {
        case.assert_returns(&slugify(&case.argument::<String>(0)));
    }
}

#[test]
fn fills_in_a_shortcuts_command() {
    for case in cases("template-variables") {
        let option = |option: &TemplateVariableOption| {
            json!({
                "name": option.name, "chip": option.chip, "description": option.description.show(),
                "hasAvailability": option.availability.is_some(),
            })
        };
        case.assert_returns(
            &SHORTCUT_TEMPLATE_VARS
                .iter()
                .map(option)
                .collect::<Vec<_>>(),
        );
    }
    for case in cases("shortcut-command") {
        let template: String = case.argument(0);
        case.assert_returns(&resolve_shortcut_command(&template, &case.argument(1)));
    }
}

// The rest has the cases of `tests/unit/worktree-placement.test.ts`, the original's own test, because the
// recorder cannot load the original.

#[test]
fn says_why_a_task_cannot_have_a_worktree() {
    let probe = |is_git_repo, is_inside_worktree, has_commits| {
        Some(WorktreeProbe {
            is_git_repo,
            is_inside_worktree,
            has_commits,
        })
    };
    let blocker = resolve_worktree_blocker;
    assert_eq!(
        blocker(probe(false, true, false), true),
        Some(WorktreeBlocker::RemoteAgent)
    );
    assert_eq!(
        blocker(probe(false, true, false), false),
        Some(WorktreeBlocker::NotARepo)
    );
    assert_eq!(
        blocker(probe(true, true, false), false),
        Some(WorktreeBlocker::NestedWorktree)
    );
    assert_eq!(
        blocker(probe(true, false, false), false),
        Some(WorktreeBlocker::NoCommits)
    );
    assert_eq!(blocker(probe(true, false, true), false), None);
    assert_eq!(blocker(None, false), None);
}

fn hint(change: impl FnOnce(&mut BranchHintInput)) -> Vec<HintPart> {
    let mut input = BranchHintInput {
        custom_branch_name: String::new(),
        branch_exists: false,
        effective_worktree: true,
        effective_base_branch: "main".to_owned(),
        base_branch_pinned: false,
        current_branch: Some("main".to_owned()),
        blocker: None,
    };
    change(&mut input);
    compute_branch_hint(&input)
}

fn hint_text(change: impl FnOnce(&mut BranchHintInput)) -> String {
    let words = |part| match part {
        HintPart::Text(text) | HintPart::Branch(text) => text,
    };
    hint(change).into_iter().map(words).collect()
}

#[test]
fn says_where_an_agent_will_work_in_a_worktree() {
    assert_eq!(
        hint_text(|_| {}),
        "Auto-generated branch will be created from main in a new worktree"
    );
    assert_eq!(
        hint_text(|input| input.custom_branch_name = "feature-x".to_owned()),
        "feature-x will be created from main in a new worktree"
    );
    let existing = |input: &mut BranchHintInput| {
        input.custom_branch_name = "feature-x".to_owned();
        input.branch_exists = true;
    };
    assert_eq!(
        hint_text(existing),
        "feature-x exists and will be checked out in a new worktree"
    );
}

#[test]
fn says_where_an_agent_will_work_in_the_project_folder() {
    let here = |change: fn(&mut BranchHintInput)| {
        hint_text(|input| {
            input.effective_worktree = false;
            change(input);
        })
    };
    let feature = |input: &mut BranchHintInput| input.custom_branch_name = "feature-x".to_owned();
    assert_eq!(
        here(feature),
        "feature-x will be created from main in the project folder"
    );
    assert_eq!(
        here(|input| {
            input.custom_branch_name = "feature-x".to_owned();
            input.branch_exists = true;
        }),
        "feature-x exists and will be checked out in the project folder"
    );
    assert_eq!(
        here(|input| {
            input.base_branch_pinned = true;
            input.effective_base_branch = "release/2.0".to_owned();
        }),
        "release/2.0 will be checked out in the project folder"
    );
    assert_eq!(
        here(|input| input.current_branch = Some("develop".to_owned())),
        "Runs in the project folder on develop"
    );
    assert_eq!(
        here(|input| input.current_branch = None),
        "Runs in the project folder"
    );
    assert_eq!(
        here(|input| input.base_branch_pinned = true),
        "Runs in the project folder on main"
    );
    assert_eq!(
        here(|input| {
            input.custom_branch_name = "feature-x".to_owned();
            input.branch_exists = true;
            input.current_branch = Some("feature-x".to_owned());
        }),
        "Runs in the project folder on feature-x"
    );
}

#[test]
fn says_only_where_when_a_worktree_is_impossible() {
    for blocker in [
        WorktreeBlocker::NotARepo,
        WorktreeBlocker::NestedWorktree,
        WorktreeBlocker::NoCommits,
    ] {
        assert_eq!(
            hint_text(|input| input.blocker = Some(blocker)),
            "Runs in the project folder"
        );
    }
    let remote = |input: &mut BranchHintInput| input.blocker = Some(WorktreeBlocker::RemoteAgent);
    assert_eq!(hint_text(remote), "Runs on the remote server");
}

#[test]
fn draws_a_branch_name_as_the_user_wrote_it() {
    let parts = hint(|input| input.custom_branch_name = "a<base/>b".to_owned());
    let expected = [
        HintPart::Branch("a<base/>b".to_owned()),
        HintPart::Text(" will be created from ".to_owned()),
        HintPart::Branch("main".to_owned()),
        HintPart::Text(" in a new worktree".to_owned()),
    ];
    assert_eq!(parts, expected);
}

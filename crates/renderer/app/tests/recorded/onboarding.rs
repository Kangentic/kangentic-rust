//! The steps of the tour, and small questions about a task or a workflow.

use kangentic_shared_types::{
    OnboardingBaseline, OnboardingStepKey, PRChecks, Session, Swimlane, Task,
};
use kangentic_ui_app::hooks::use_onboarding_progress::{
    ONBOARDING_STEP_COUNT, OnboardingDefaults, build_swimlane_signature,
    derive_onboarding_progress, resolve_auto_spawn_lane,
};
use kangentic_ui_app::hooks::use_pr_checks::{pr_fix_count, task_has_checkable_pr};
use kangentic_ui_app::hooks::use_workflow_agent_working::select_agent_session;
use kangentic_ui_stores_board::Shared;
use serde_json::Value;

use crate::check;
use crate::fakes::{session, swimlane, task};

fn lanes(values: &[Value]) -> Vec<Shared<Swimlane>> {
    values
        .iter()
        .map(|fields| Shared::new(swimlane(fields)))
        .collect()
}

fn tasks(values: &[Value]) -> Vec<Shared<Task>> {
    values
        .iter()
        .map(|fields| Shared::new(task(fields)))
        .collect()
}

#[test]
fn the_shape_of_a_board() {
    check("build-swimlane-signature", |case| {
        build_swimlane_signature(&lanes(&case.argument::<Vec<Value>>(0)))
    });
}

#[test]
fn the_column_to_drag_to() {
    check("resolve-auto-spawn-lane", |case| {
        let lane = resolve_auto_spawn_lane(&lanes(&case.argument::<Vec<Value>>(0)));
        lane.map(|lane| lane.id.clone())
    });
}

#[test]
fn the_steps_of_the_tour() {
    check("derive-onboarding-progress", |case| {
        let progress = derive_onboarding_progress(
            &tasks(&case.argument::<Vec<Value>>(0)),
            &lanes(&case.argument::<Vec<Value>>(1)),
            case.argument::<Option<OnboardingBaseline>>(2).as_ref(),
            case.argument::<Option<OnboardingDefaults>>(3).as_ref(),
            &case.argument::<Vec<OnboardingStepKey>>(4),
        );
        assert_eq!(
            progress.complete,
            progress.done_count == ONBOARDING_STEP_COUNT
        );
        progress
    });
}

#[test]
fn what_an_agent_could_fix() {
    check("pr-fix-count", |case| {
        let task = case
            .argument::<Option<Value>>(0)
            .map(|fields| task(&fields));
        let checks: Option<PRChecks> = case.argument(1);
        (
            task_has_checkable_pr(task.as_ref()),
            pr_fix_count(task.as_ref(), checks.as_ref()),
        )
    });
}

#[test]
fn the_session_of_a_workflow() {
    check("select-agent-session", |case| {
        let sessions: Vec<Shared<Session>> = case
            .argument::<Vec<Value>>(0)
            .iter()
            .map(|fields| Shared::new(session(fields)))
            .collect();
        select_agent_session(&sessions, &case.argument::<String>(1))
            .map(|session| session.id.clone())
    });
}

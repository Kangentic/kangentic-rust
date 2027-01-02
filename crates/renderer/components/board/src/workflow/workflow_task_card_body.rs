//! The card of a task in a workflow: a strip with its route on top, and what it waits for below.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_domain::workflows::{board_ends, route_steps, task_place};
use kangentic_shared_types::{OrUnknown, SwimlaneRole, Task, WorkflowState};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_stores_board::screen::{BOARD, use_shown};
use kangentic_ui_stores_board::{Shared, lanes_on_same_board};
use kangentic_ui_utils_board::board::board_workflow::{
    BoardWorkflow, board_waiting, board_workflow_source, to_board_workflow,
};

use crate::board_page::{lane_role, use_board_page};
use crate::card::card_links_preview::use_card_links_preview;
use crate::card::card_strip::{CardDensity, card_strip_bleed_class};
use crate::card::task_card_view::{TaskCardBody, TaskCardViewModel, WorkflowWaitingBar};
use crate::open::WorkflowCardStrip;

/// `useBoardWorkflow`: the workflow a card belongs to, once its summary is here.
#[must_use]
pub fn use_board_workflow(task: &Shared<Task>) -> Option<BoardWorkflow> {
    let page = use_board_page();
    let board_project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let task = task.clone();
    use_store(page.workflows.store(), move |state| {
        // Every card reads this at each change, so it copies only the project its own workflow is in.
        let home = task.workflow_project_id.as_ref();
        let home = home.filter(|id| Some(id.as_str()) != board_project_id.as_deref());
        let homes = home
            .and_then(|id| Some((id.clone(), state.home_summaries.get(id)?.to_vec())))
            .into_iter()
            .collect();
        let source =
            board_workflow_source(&state.summaries, &homes, &task, board_project_id.as_deref())?;
        Some(to_board_workflow(&source))
    })
}

#[component]
fn BoardWorkflowStrip(
    task: Shared<Task>,
    workflow: Option<BoardWorkflow>,
    density: CardDensity,
    interactive: bool,
) -> Element {
    let others = &use_board_page().others;
    let strip = use_element_ref();
    use_card_links_preview(&strip, &task.id, workflow.as_ref(), interactive);
    // The list of one board is a new one each time it is made, which would draw the strip at every change of the store.
    let all_lanes = use_shown(&BOARD, (), |state, ()| state.swimlanes.clone());
    let swimlanes = use_memo_with((all_lanes, task.swimlane_id.clone()), |(lanes, lane_id)| {
        lanes_on_same_board(lanes, lane_id)
    });
    let Some(workflow) = workflow else {
        return VNode::empty();
    };
    let lanes: Vec<_> = swimlanes.iter().map(|lane| (**lane).clone()).collect();
    let icon = others.workflow_glyph(workflow.color_slot);
    let leading = others.workflow_strip_label(icon, workflow.title, "gap-[5px] text-fg-muted");
    let drawn = others.workflow_card_strip(WorkflowCardStrip {
        leading,
        steps: Rc::new(route_steps(&lanes, &task, &Default::default(), None)),
        ends: Rc::new(board_ends(&lanes)),
        place: task_place(&lanes, &task),
    });
    rsx! {
        div {
            class: card_strip_bleed_class(&density),
            "data-workflow-id": workflow.workflow_id,
            onmounted: move |event| strip.keep(&event),
            {drawn}
        }
    }
}

#[component]
pub fn WorkflowTaskCardBody(
    task: Shared<Task>,
    view: TaskCardViewModel,
    density: CardDensity,
    /// False for the card under the pointer in a drag.
    interactive: bool,
) -> Element {
    let workflow = use_board_workflow(&task);
    let in_to_do = use_shown(&BOARD, task.swimlane_id.clone(), |state, swimlane_id| {
        let lane = state.swimlanes.iter().find(|lane| lane.id == *swimlane_id);
        lane.is_some_and(|lane| lane_role(lane) == Some(SwimlaneRole::Todo))
    });
    let waiting = board_waiting(workflow.as_ref());
    // An empty footer still stands for one, as in the original: the attachment count stays away.
    let idle_footer = in_to_do.then(|| match waiting {
        Some(waiting) => rsx! {
            WorkflowWaitingBar { label: waiting.label, paused: waiting.paused }
        },
        None => VNode::empty(),
    });
    let stalled = workflow.as_ref().is_some_and(|workflow| {
        workflow.state == OrUnknown::Known(WorkflowState::Running)
            && workflow.stall_reason.is_some()
    });
    rsx! {
        BoardWorkflowStrip { task: task.clone(), workflow, density: density.clone(), interactive }
        TaskCardBody { task, view, density, idle_footer, stalled }
    }
}

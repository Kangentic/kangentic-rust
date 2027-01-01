//! A card on the canvas with its ports.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_flow_canvas::geometry::{HandleType, Side};
use kangentic_flow_canvas::{Flow, Handle, NodeView};
use kangentic_i18n::t;
use kangentic_shared_types::{Number, WorkflowBoardEnds, WorkflowViewTask};
use kangentic_ui_stores_board::Shared;

use crate::canvas::workflow_canvas_card::{WorkflowCanvasCard, WorkflowWaiting};
use crate::canvas::workflow_canvas_context::use_workflow_detail;
use crate::canvas::workflow_graph::{find_task, link_refusal, task_label};
use crate::canvas::workflow_layout::PORT_OFFSET_Y;

/// What a card shows.
#[derive(Debug, Clone)]
pub struct WorkflowNodeData {
    pub view_task: Shared<WorkflowViewTask>,
    pub waiting: Option<WorkflowWaiting>,
    pub can_wait: bool,
    pub can_block: bool,
    pub editable: bool,
    pub project_name: String,
    /// The Done color of a card from another board.
    pub done_color: Option<String>,
    pub ends: Option<Rc<WorkflowBoardEnds>>,
}

/// The same one as long as nothing the card shows has changed.
pub type NodeData = Shared<WorkflowNodeData>;

/// Whether two cards show the same, so that the older one can stay.
///
/// The original draws every card again when the workflow was read again. Here one with the same task in it stays.
/// Without a new read, the original does not look at the name of the project, which is a text for a project that is
/// gone: it stays in the old language after a language change. Kept.
#[must_use]
pub fn is_same_data(one: &WorkflowNodeData, other: &WorkflowNodeData) -> bool {
    let no_end = |ends: &WorkflowBoardEnds| ends.todo.is_none() && ends.done.is_none();
    let same_ends = match (&one.ends, &other.ends) {
        (Some(one), Some(other)) => one == other,
        (Some(ends), None) | (None, Some(ends)) => no_end(ends),
        (None, None) => true,
    };
    let is_same_read = one.view_task == other.view_task;
    (is_same_read || (*one.view_task == *other.view_task && one.project_name == other.project_name))
        && one.can_wait == other.can_wait
        && one.can_block == other.can_block
        && one.editable == other.editable
        && one.done_color == other.done_color
        && one.waiting == other.waiting
        && same_ends
}

const IN_PORT_CLASS: &str =
    "workflow-port-in !w-2.5 !h-2.5 !rounded-full !border-2 !border-accent-fg !bg-surface";
const HIDDEN_IN_PORT_CLASS: &str =
    "workflow-port-in !w-2.5 !h-2.5 !opacity-0 !pointer-events-none !border-0";
const OUT_PORT_CLASS: &str =
    "workflow-port-out !w-2.5 !h-2.5 !rounded-full !border-2 !border-accent-fg !bg-surface";
const HIDDEN_OUT_PORT_CLASS: &str =
    "workflow-port-out !w-2.5 !h-2.5 !opacity-0 !pointer-events-none !border-0";
/// The whole card takes a link, not its port alone.
const CARD_TARGET_CLASS: &str = "workflow-card-target !absolute !inset-0 !w-full !h-full !min-w-0 !min-h-0 !rounded-md !border-0 !bg-transparent !opacity-0 !transform-none";
pub const LINK_HINT_CLASS: &str = "workflow-link-hint pointer-events-none whitespace-nowrap px-2.5 py-2 rounded-md border border-edge-input bg-surface-raised shadow-xl text-xs text-fg-tertiary";

/// What a release on this card would do, while a link is over it.
#[component]
fn LinkDropHint(flow: Flow<NodeData>, node_id: Rc<str>) -> Element {
    let detail = use_workflow_detail();
    let hover = use_memo({
        let node_id = Rc::clone(&node_id);
        move || {
            let connection = flow.connection()?;
            let is_here = connection.to.as_ref().is_some_and(|to| to.key == node_id);
            let blocker = &connection.from.key;
            let is_over = is_here && *blocker != node_id;
            is_over.then(|| (Rc::clone(blocker), connection.is_valid == Some(true)))
        }
    })();
    let (Some((blocker_key, is_valid)), Some(detail)) = (hover, detail) else {
        return VNode::empty();
    };
    let detail = detail();
    let (Some(blocker), Some(blocked)) = (
        find_task(&detail, &blocker_key),
        find_task(&detail, &node_id),
    ) else {
        return VNode::empty();
    };
    let refusal = if is_valid {
        None
    } else {
        link_refusal(&detail, &blocker_key, &node_id)
    };
    if !is_valid && refusal.is_none() {
        return VNode::empty();
    }
    let verdict = if refusal.is_some() {
        "refused"
    } else {
        "valid"
    };
    let text = refusal.clone().unwrap_or_else(|| {
        t!(
            "Release to make {blockedLabel} wait for {blockerLabel}",
            blockedLabel = task_label(blocked),
            blockerLabel = task_label(blocker)
        )
    });
    rsx! {
        if refusal.is_none() {
            div {
                class: "workflow-link-target absolute inset-0 rounded-md pointer-events-none",
                "aria-hidden": "true",
                "data-testid": "workflow-link-target",
            }
            span {
                class: "absolute left-0 w-3.5 h-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-accent ring-4 ring-accent/30 pointer-events-none",
                style: "top: {Number::new(PORT_OFFSET_Y)}px;",
                "aria-hidden": "true",
                "data-testid": "workflow-link-target-port",
            }
        }
        div {
            class: "{LINK_HINT_CLASS} absolute left-0 -top-11",
            "data-testid": "workflow-link-hint",
            "data-link-verdict": verdict,
            {text}
        }
    }
}

/// What the canvas draws a card with.
pub fn workflow_task_node(view: NodeView<NodeData>) -> Element {
    rsx! {
        WorkflowTaskNode {
            flow: view.flow,
            id: view.id,
            data: view.data,
            selected: view.selected,
        }
    }
}

#[component]
pub fn WorkflowTaskNode(
    flow: Flow<NodeData>,
    id: Rc<str>,
    data: NodeData,
    selected: bool,
) -> Element {
    let shows_target = data.editable && data.can_wait;
    let shows_source = data.editable && data.can_block;
    let in_class = if shows_target {
        IN_PORT_CLASS
    } else {
        HIDDEN_IN_PORT_CLASS
    };
    let out_class = if shows_source {
        OUT_PORT_CLASS
    } else {
        HIDDEN_OUT_PORT_CLASS
    };
    rsx! {
        div {
            class: "workflow-node relative rounded-md",
            style: "width: 256px;",
            "data-no-dismiss": "true",
            Handle {
                flow: flow.clone(),
                node_id: Rc::clone(&id),
                handle_type: HandleType::Target,
                position: Side::Left,
                is_connectable: shows_target,
                class: in_class,
                top: PORT_OFFSET_Y,
            }
            WorkflowCanvasCard {
                view_task: data.view_task.clone(),
                selected,
                waiting: data.waiting.clone(),
                project_name: data.project_name.clone(),
                done_color: data.done_color.clone(),
                ends: data.ends.clone(),
            }
            Handle {
                flow: flow.clone(),
                node_id: Rc::clone(&id),
                handle_type: HandleType::Source,
                position: Side::Right,
                is_connectable: shows_source,
                class: out_class,
                top: PORT_OFFSET_Y,
            }
            if data.editable {
                Handle {
                    flow: flow.clone(),
                    node_id: Rc::clone(&id),
                    id: "card",
                    handle_type: HandleType::Target,
                    position: Side::Left,
                    is_connectable: true,
                    class: CARD_TARGET_CLASS,
                }
            }
            LinkDropHint { flow, node_id: id }
        }
    }
}

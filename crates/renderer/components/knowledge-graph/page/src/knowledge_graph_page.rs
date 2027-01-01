//! The Knowledge Graph over the board, beside the rail: `KnowledgeGraphPage.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::PopOutDescriptor;
use kangentic_ui_common::layout::app_chrome::{BESIDE_RAIL_CLASS, PAGE_HEADER_CLASS};
use kangentic_ui_common::page::{is_key, use_document_bubble};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::BRAIN;
use kangentic_ui_pop_out::detachable_surface_header::DetachableSurfaceHeader;
use kangentic_ui_stores::projects::OpenProjectOutcome;
use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_window_manager::context::RevealTask;

use crate::app::{KnowledgeGraphApp, use_knowledge_graph_app};
use crate::knowledge_graph_detail_layer::KnowledgeGraphDetailLayer;
use crate::lazy_knowledge_graph::LazyKnowledgeGraph;
use crate::open_knowledge_graph_settings::{
    open_answer_agent_settings, open_knowledge_graph_settings,
};

#[component]
pub fn KnowledgeGraphPage() -> Element {
    let app = use_knowledge_graph_app();
    let status_bar_visible =
        use_store(app.configs.store(), |state| state.config.status_bar_visible);
    {
        let app = app.clone();
        use_document_bubble(true, "keydown", move |event| {
            // The settings lie over this page, and a conversation over the map closes itself on the same key.
            let is_covered =
                app.configs.get().settings_open || !app.windows.get().windows.is_empty();
            if is_key(&event, "Escape") && !is_covered {
                app.graph.close();
            }
        });
    }
    let reveal = {
        let app = app.clone();
        use_callback(move |task| reveal_task_on_board(&app, task))
    };
    let choose_agent = {
        let app = app.clone();
        move |()| open_answer_agent_settings(&app.configs)
    };
    let open_settings = move |()| open_knowledge_graph_settings(&app.configs);
    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    rsx! {
        div {
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} z-[42]",
            "data-testid": "knowledge-graph-page",
            "data-dismiss-layer": "knowledge-graph",
            div { class: "h-full bg-surface flex flex-col",
                DetachableSurfaceHeader {
                    descriptor: PopOutDescriptor::KnowledgeGraph {},
                    class: PAGE_HEADER_CLASS,
                    pop_out_labeled: true,
                    Icon {
                        icon: BRAIN,
                        size: 18.0,
                        class: "text-fg-muted flex-shrink-0",
                        "aria-hidden": "true",
                    }
                    h1 { class: "text-sm font-semibold text-fg", {t!("Knowledge Graph")} }
                }
                LazyKnowledgeGraph {
                    onchooseansweragent: choose_agent,
                    onrevealtask: reveal,
                    onopensettings: open_settings,
                }
            }
            KnowledgeGraphDetailLayer {
                bottom_inset_class: bottom,
                left_inset_class: BESIDE_RAIL_CLASS,
                onrevealtask: reveal,
            }
        }
    }
}

/// Closes the graph, which would cover the task, and opens the task on the board, in its own project.
fn reveal_task_on_board(app: &KnowledgeGraphApp, task: RevealTask) {
    app.graph.close();
    let current = app
        .projects
        .get()
        .current_project
        .as_ref()
        .map(|project| project.id.clone());
    let elsewhere = task
        .project_id
        .filter(|id| !id.is_empty() && current.as_ref() != Some(id));
    let Some(project_id) = elsewhere else {
        app.replica
            .set_detail_task_id(Some(&task.task_id), DetailOptions::default());
        return;
    };
    let sessions = app.sessions.clone();
    drop(sessions.set(|state| state.pending_open_task_id = Some(task.task_id)));
    let opening = app.projects.open_project(&project_id);
    Screens::here().spawn(async move {
        if opening.await != OpenProjectOutcome::Opened {
            drop(sessions.set(|state| state.pending_open_task_id = None));
        }
    });
}

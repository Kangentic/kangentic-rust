use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_content::artifacts::local_artifacts::never_copied;
use kangentic_shared_content::artifacts::viewer_protocol::{
    MOUSE_BACK_BUTTON, MOUSE_FORWARD_BUTTON, ViewerPlace, ViewerViewState,
};
use kangentic_shared_types::{
    ArtifactsPlace, ConfigPatch, LocalArtifact, OrUnknown, SessionStatus, Task,
};
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::local_artifacts::{artifact_link_copy_key, local_artifacts_key};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_after_children;
use serde_json::{Map, Value};
use wasm_bindgen::JsCast;

use super::agent::agent_back_button::AgentBackButton;
use super::agent::artifact_agent::use_artifact_agent;
use super::agent::artifact_agent_drawer::ArtifactAgentDrawer;
use super::artifact_detail::ArtifactDetail;
use super::artifacts_view_model::{Building, link_name};
use super::designer_sign::DesignerEdge;
use super::floating_pill::FloatingRow;
use super::links::link_opening_view::{LinkCopy, LinkOpeningView};
use super::overview::artifacts_intro_card::ArtifactsIntroCard;
use super::overview::artifacts_overview::ArtifactsOverview;
use super::overview::canvas_dots::CANVAS_DOTS;
use crate::app::use_artifacts_app;
use crate::artifacts::artifact_agent_state::{DesignerState, use_designer_state};
use crate::messages::WarmAgent;

/// The view slides over the terminal, or away from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactsViewMotion {
    Enter,
    Exit,
}

impl ArtifactsViewMotion {
    const fn name(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Exit => "exit",
        }
    }

    const fn class(self) -> &'static str {
        match self {
            Self::Enter => "artifacts-view-in",
            Self::Exit => "artifacts-view-out",
        }
    }
}

/// What an agent builds for the task now. It ends when the agent's session does.
fn use_building_end(project_id: &str, task_id: &str) -> Option<Building> {
    let app = use_artifacts_app();
    let key = local_artifacts_key(project_id, task_id);
    let building = use_store(app.local_artifacts.store(), move |state| {
        state.building.get(&key).map(Building::from)
    });
    let session_id = building
        .as_ref()
        .map(|building| building.session_id.clone())
        .filter(|session_id| !session_id.is_empty());
    let session_gone = use_store(app.sessions.store(), move |state| {
        let Some(session_id) = &session_id else {
            return false;
        };
        let session = state.sessions.iter().find(|entry| entry.id == *session_id);
        session.is_none_or(|session| {
            matches!(
                session.status,
                SessionStatus::Exited | SessionStatus::Suspended
            )
        })
    });
    let of = (
        building.clone(),
        session_gone,
        project_id.to_owned(),
        task_id.to_owned(),
    );
    use_effect_after_children(of, move |(building, session_gone, project_id, task_id)| {
        if building.is_some() && *session_gone {
            app.local_artifacts
                .store()
                .set(|state| state.end_building(project_id, task_id));
        }
    });
    building
}

/// The artifacts of a task: all of them, or the open one.
#[component]
pub fn ArtifactsView(
    task: Task,
    project_id: String,
    /// It is the pane in front.
    showing: bool,
    /// The keys are for its window.
    owns_keys: bool,
    onshowagent: EventHandler<()>,
    /// Escape on the canvas closes the window once nothing is left to take back. Only a window of its own hands it
    /// over: over the board Escape never closes the window of an open view.
    onclosewindow: Option<EventHandler<()>>,
    motion: Option<ArtifactsViewMotion>,
    onmotionend: Option<EventHandler<()>>,
) -> Element {
    let app = use_artifacts_app();
    let root = use_element_ref();
    let key = local_artifacts_key(&project_id, &task.id);
    let entry = use_store(app.local_artifacts.store(), move |state| {
        state.by_key.get(&key).cloned()
    });
    let of_task = task.id.clone();
    let (selected_id, saved_place, link_url) = use_store(app.sessions.store(), move |state| {
        (
            state.artifacts_selected.get(&of_task).cloned(),
            state.artifacts_place.get(&of_task).cloned(),
            state.artifacts_link.get(&of_task).cloned(),
        )
    });
    let select = use_callback({
        let (app, task_id) = (app.clone(), task.id.clone());
        move |artifact_id: Option<String>| {
            app.sessions
                .set_artifacts_selected(&task_id, artifact_id.as_deref());
        }
    });
    let theme = use_store(app.configs.store(), |state| state.shown_theme());
    let building = use_building_end(&project_id, &task.id);
    let show_intro = use_store(app.configs.store(), |state| {
        !state.loading && !state.config.artifacts_intro_seen
    });
    let artifact_agent = use_artifact_agent(&project_id, &task);
    use_effect_after_children((project_id.clone(), task.id.clone()), {
        let app = app.clone();
        move |(project_id, task_id)| {
            drop(app.local_artifacts.fetch_task(project_id, task_id));
            let (project_id, task_id) = (project_id.clone(), task_id.clone());
            Subscription::new(move || {
                app.local_artifacts
                    .store()
                    .set(|state| state.forget_task(&project_id, &task_id));
            })
        }
    });

    let artifacts = entry.as_ref().and_then(|entry| entry.artifacts.clone());
    let is_selected = |artifact: &&LocalArtifact| {
        Some(&artifact.id) == selected_id.as_ref() && !never_copied(artifact)
    };
    let selected = artifacts
        .as_ref()
        .and_then(|artifacts| artifacts.iter().find(is_selected))
        .cloned();
    let copy_key = link_url
        .as_ref()
        .map(|url| artifact_link_copy_key(&project_id, &task.id, url));
    let link_copy = use_store(app.local_artifacts.store(), move |state| {
        state
            .link_copies
            .get(copy_key.as_ref()?)
            .map(LinkCopy::from)
    });
    let copied_id = match &link_copy {
        Some(LinkCopy::Saved { artifact_id }) => Some(artifact_id.clone()),
        _ => None,
    };
    let is_listed = |id: &String| {
        let listed = artifacts.as_ref();
        listed.is_some_and(|artifacts| artifacts.iter().any(|artifact| artifact.id == *id))
    };
    let copied_is_listed = copied_id.as_ref().is_some_and(is_listed);
    let link_is_over = link_url.is_some()
        && (matches!(
            link_copy,
            None | Some(LinkCopy::Unopened { shows_live: false })
        ) || (copied_id.is_some() && artifacts.is_some() && !copied_is_listed));
    use_effect_after_children(
        (copied_id, copied_is_listed, link_is_over, task.id.clone()),
        {
            let app = app.clone();
            move |(copied_id, copied_is_listed, link_is_over, task_id)| match copied_id {
                Some(copied_id) if *copied_is_listed => select.call(Some(copied_id.clone())),
                _ if *link_is_over => {
                    app.sessions
                        .set(|state| state.set_artifacts_link(task_id, None));
                }
                _ => {}
            }
        },
    );
    let opening_link = link_url.zip(link_copy).filter(|_| !link_is_over);
    let warmed = (
        showing && selected.is_some(),
        artifact_agent.design_agent.clone(),
        project_id.clone(),
        task.id.clone(),
        task.swimlane_id.clone(),
        task.worktree_path.clone(),
    );
    use_effect_after_children(warmed, {
        let app = app.clone();
        move |(shows_one, design_agent, project_id, task_id, _, _)| {
            if !shows_one || design_agent.as_ref().is_none_or(String::is_empty) {
                return;
            }
            let warmed = app.ask(WarmAgent {
                task_id: task_id.clone(),
                project_id: project_id.clone(),
            });
            let ids = app.ids.clone();
            drop(app.start(async move {
                if let Err(error) = warmed.await {
                    ids.report_failure("artifacts", "warm_agent", &error);
                }
            }));
        }
    });
    let selection_is_gone = artifacts.is_some()
        && selected_id.as_ref().is_some_and(|id| !id.is_empty())
        && selected.is_none();
    use_effect_after_children(selection_is_gone, move |is_gone| {
        if *is_gone {
            select.call(None);
        }
    });
    // Where the mouse's Forward button goes.
    let left_id = use_hook(|| Rc::new(Cell::new(None::<String>)));
    let onback = use_callback({
        let left_id = Rc::clone(&left_id);
        move |()| {
            if let Some(selected_id) = selected_id.clone().filter(|id| !id.is_empty()) {
                left_id.set(Some(selected_id));
            }
            select.call(None);
        }
    });
    let dismiss_intro = {
        let app = app.clone();
        move |()| {
            let seen = Map::from_iter([("artifactsIntroSeen".to_owned(), Value::Bool(true))]);
            let saved = app.configs.update_config(ConfigPatch(seen));
            let ids = app.ids.clone();
            drop(app.start(async move {
                if let Err(error) = saved.await {
                    ids.report_failure("artifacts", "intro_seen", &error);
                }
            }));
        }
    };

    let is_inside = selected.is_some() || opening_link.is_some();
    let listed_ids: Vec<String> = artifacts
        .iter()
        .flatten()
        .map(|artifact| artifact.id.clone())
        .collect();
    let onmouseup = {
        let root = root.clone();
        move |event: MouseEvent| {
            let Some(event) = event.web() else {
                return;
            };
            let button = event
                .dyn_ref::<web_sys::MouseEvent>()
                .map(web_sys::MouseEvent::button);
            let is_back = button == Some(MOUSE_BACK_BUTTON);
            if !(is_back || button == Some(MOUSE_FORWARD_BUTTON))
                || !root.contains(page::target_node(&event).as_ref())
            {
                return;
            }
            event.prevent_default();
            if is_back {
                if is_inside {
                    onback.call(());
                }
            } else if !is_inside {
                let left = left_id.take();
                left_id.set(left.clone());
                if let Some(left) = left.filter(|left| listed_ids.contains(left)) {
                    select.call(Some(left));
                }
            }
        }
    };
    let agent_button = rsx! {
        AgentBackButton { task_id: task.id.clone(), onshowagent }
    };
    let designer_working =
        use_designer_state(Some(&project_id), &task.id) == Some(DesignerState::Working);
    // Only a view on the screen draws it. So one that is shown again has it at once, and a hidden one moves nothing.
    let designer_sign = showing.then_some(designer_working);
    let motion_class = motion.map_or("", ArtifactsViewMotion::class);
    let task_id = task.id.clone();
    let shown = if let Some((url, copy)) = opening_link {
        let name = link_name(
            &url,
            &task.artifacts,
            artifacts.as_deref().unwrap_or_default(),
        );
        rsx! {
            for url in [url] {
                LinkOpeningView {
                    key: "{url}",
                    project_id: project_id.clone(),
                    task_id: task_id.clone(),
                    url: url.clone(),
                    name: name.clone(),
                    copy: copy.clone(),
                    onback,
                    agent_button: agent_button.clone(),
                    designer_sign,
                }
            }
        }
    } else if let Some(selected) = selected {
        let place = saved_place.filter(|place| place.artifact_id == selected.id);
        let initial_view = place.map(|place| ViewerPlace {
            view: ViewerViewState {
                x: place.x,
                y: place.y,
                zoom: place.zoom,
                fit: place.fit.as_ref().and_then(OrUnknown::known),
            },
            fit_board: place.fit_board.clone(),
            rest_board: place.rest_board.clone(),
        });
        let building = building.filter(|building| building.artifact_id == selected.id);
        let onview = {
            let (sessions, task_id, artifact_id) =
                (app.sessions.clone(), task_id.clone(), selected.id.clone());
            move |place: ViewerPlace| {
                let view = place.view;
                let place = ArtifactsPlace {
                    artifact_id: artifact_id.clone(),
                    x: view.x,
                    y: view.y,
                    zoom: view.zoom,
                    fit: view.fit.map(OrUnknown::from),
                    fit_board: place.fit_board,
                    rest_board: place.rest_board,
                };
                sessions.set_artifacts_place(&task_id, place);
            }
        };
        rsx! {
            for selected in [selected] {
                ArtifactDetail {
                    key: "{selected.id}",
                    task_id: task_id.clone(),
                    project_id: project_id.clone(),
                    artifact: selected.clone(),
                    showing,
                    owns_keys,
                    theme: theme.clone(),
                    building: building.clone(),
                    initial_view: initial_view.clone(),
                    onview: onview.clone(),
                    onback,
                    agent: artifact_agent.clone(),
                    agent_button: agent_button.clone(),
                    onshowagent,
                    onclosewindow,
                    designer_working,
                }
            }
        }
    } else {
        rsx! {
            div { class: "relative flex min-h-0 flex-1 flex-col",
                ArtifactsOverview {
                    task,
                    project_id: project_id.clone(),
                    showing,
                    owns_keys,
                    artifacts,
                    failed: entry.is_some_and(|entry| entry.failed),
                    onopen: move |artifact_id: String| select.call(Some(artifact_id)),
                    designer_sign,
                }
                if let Some(working) = designer_sign {
                    DesignerEdge { working }
                }
                FloatingRow { left: rsx! {}, right: agent_button }
            }
        }
    };
    let mounted = root.clone();
    rsx! {
        div {
            onmounted: move |event| mounted.keep(&event),
            class: "absolute inset-0 z-10 flex flex-col bg-surface {motion_class}",
            style: CANVAS_DOTS,
            "data-testid": "artifacts-view",
            "data-motion": motion.map(ArtifactsViewMotion::name),
            onanimationend: move |event| {
                let target = event.web().and_then(|event| page::target_node(&event));
                let is_own = target.is_some_and(|target| root.get().is_some_and(|root| *root == target));
                if let Some(onmotionend) = onmotionend.filter(|_| is_own && motion.is_some()) {
                    onmotionend.call(());
                }
            },
            onmouseup,
            {shown}
            ArtifactAgentDrawer {
                project_id,
                task_id,
                design_agent: artifact_agent.design_agent,
                task_agent: artifact_agent.task_agent,
            }
            if show_intro && showing {
                ArtifactsIntroCard { ondismiss: dismiss_intro }
            }
        }
    }
}

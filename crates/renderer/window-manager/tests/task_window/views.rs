//! What other crates give the task window, as plain parts. The example pages have the same.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, SessionStatus};
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_hooks::use_link_opener::Links;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::sessions::{DetailOptions, SessionReplica};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_ui_utils_text::links::pop_out_link_browser::PopOutBrowsers;
use kangentic_ui_utils_text::links::task_link_browser::{TaskBrowserStores, TaskLinkBrowsers};
use kangentic_ui_window_manager::views::{
    ArtifactsViewInput, ConversationBodyLook, ConversationInput, ConversationView,
    TaskWorkflowPanelInput, WindowViews,
};
use kangentic_ui_window_manager::{ManagedWindow, WindowsApp};
use serde_json::json;

use super::shared::elsewhere::part;
use super::shared::sorted;
use super::stage::Scene;

/// What other crates draw in the window, as the stand-ins of the recorder have it.
#[derive(Default)]
pub struct Views {
    /// Whether the drawer of the artifacts can have the terminal of the agent.
    pub has_drawer: Cell<bool>,
    /// The way to close its window that the Artifacts view was given, once it is drawn.
    #[allow(dead_code, reason = "a test reads it, and the example pages do not")]
    pub close_window: Cell<Option<Option<Callback<()>>>>,
}

impl WindowViews for Views {
    fn use_conversation(&self, of: ConversationInput) -> ConversationView {
        let mut copied = use_signal(|| false);
        let copy_markdown = use_callback(move |()| copied.set(true));
        let jump_to_start = use_callback(|()| tracing::info!("jump to the start"));
        ConversationView {
            has_response: true,
            task_id: Some("task-1".to_owned()),
            task_title: "Extract auth middleware".to_owned(),
            copied: copied(),
            copy_markdown,
            jump_to_start: Some(jump_to_start),
            body: Draw::from(move |look: ConversationBodyLook| {
                rsx! {
                    div { class: "flex-1 min-h-0 p-4 text-sm text-fg-muted", tabindex: "-1",
                        "The conversation of {of.anchor_session_id}. Follows new messages: {look.auto_follow_new_messages}"
                    }
                }
            }),
        }
    }
    fn command_terminal(&self, window: Shared<ManagedWindow>, _: bool) -> Element {
        rsx! {
            div { class: "h-full p-4 text-sm text-fg-muted", tabindex: "-1", {window.anchor.clone()} }
        }
    }
    fn artifacts_view(&self, of: ArtifactsViewInput) -> Element {
        self.close_window.set(Some(of.on_close_window));
        let mut given = json!({
            "ownsKeys": of.owns_keys,
            "projectId": of.project_id,
            "showing": of.showing,
            "task": of.task.id,
        });
        if let Some(motion) = of.motion {
            given["motion"] = json!(format!("{motion:?}").to_lowercase());
        }
        let given = sorted(given).to_string();
        rsx! {
            other-part {
                "data-testid": "ArtifactsView",
                "given": given,
                onclick: move |_| of.on_show_agent.call(()),
                onanimationend: move |_| of.on_motion_end.call(()),
            }
        }
    }
    fn use_drawer_may_hold_task_session(&self, _: Option<&str>, _: &str) -> bool {
        self.has_drawer.get()
    }
    fn task_workflow_panel(&self, of: TaskWorkflowPanelInput) -> Element {
        let given = json!({ "projectId": of.task_project_id, "task": of.task.id });
        part("TaskWorkflowPanel", given, Some(of.onclose))
    }
    fn runnable_shortcuts(
        &self,
        shortcuts: &[BoardConfigGetShortcutsResultItem],
    ) -> Vec<BoardConfigGetShortcutsResultItem> {
        shortcuts.to_vec()
    }
}

/// What a link finds that knows only the task. A window of its own for the pane is asked by the task window here.
#[derive(Clone)]
struct Browsers(SessionReplica);

impl TaskBrowserStores for Browsers {
    fn is_pop_out_window(&self) -> bool {
        false
    }
    fn is_browser_enabled(&self) -> bool {
        true
    }
    fn has_open_project(&self) -> bool {
        true
    }
    fn running_session_project_id(&self, task_id: &str) -> Option<String> {
        let sessions = self.0.store().get();
        let session = sessions.session_by_task_id.get(task_id)?;
        (session.status == SessionStatus::Running).then(|| session.project_id.clone())
    }
    fn is_popped_out(&self, _: &str) -> bool {
        false
    }
    fn set_detail_task_id(&self, task_id: &str) {
        self.0
            .set_detail_task_id(Some(task_id), DetailOptions::default());
    }
}

impl PopOutBrowsers for Browsers {
    fn navigate_pop_out(
        &self,
        _: &str,
        _: &str,
        _: &str,
    ) -> LocalBoxFuture<'static, Result<bool, CaughtError>> {
        Box::pin(async { Ok(false) })
    }
}

pub fn links(
    app: &WindowsApp,
    replica: &SessionReplica,
    scene: &Rc<Scene>,
    spawn: Rc<dyn Spawn>,
) -> Links {
    let (scene, stores) = (Rc::clone(scene), Browsers(replica.clone()));
    Links {
        browsers: TaskLinkBrowsers::new(
            Rc::new(stores.clone()),
            Rc::new(stores),
            Rc::clone(&app.timers),
            spawn,
            Rc::new(RendererFailures::new(String::new)),
        ),
        config: app.configs.clone(),
        sessions: app.sessions.clone(),
        pop_outs: app.pop_outs.clone(),
        projects: app.projects.clone(),
        open_external: Rc::new(move |url| scene.note(json!(["call", "shell.openExternal", url]))),
        is_mac: false,
    }
}

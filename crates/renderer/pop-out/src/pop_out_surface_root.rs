use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::pop_out::AwaitAdoption;
use kangentic_i18n::language;
use kangentic_shared_domain::browser::parse_command_terminal_browser_owner;
use kangentic_shared_domain::command_terminal::command_terminal_display_name;
use kangentic_shared_domain::pop_out::{
    PopOutScope, format_task_anchor, pop_out_scope, resolve_surface_title,
};
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::{PopOutAdoption, PopOutDescriptor, PopOutKind};
use serde_json::Value;

use super::app::use_pop_out_app;
use super::pop_out_window_frame::PopOutWindowFrame;
use super::read_descriptor::read_pop_out_descriptor;
use super::roots::PrewarmDiffEditor;
use super::surface_registry::{draw_root, get_surface};
use super::use_pop_out_bootstrap::{follow_config, use_pop_out_bootstrap};
use kangentic_ui_stores_board::screen::{
    BOARD, Life, SESSIONS, use_effect_after_children, use_shown,
};

const TOAST_BOTTOM_OFFSET_PX: u32 = 12;

/// A window built before anybody opened it. It shows an empty frame, and becomes the window that an open asks
/// for.
#[component]
pub fn PopOutWarmShell(kind: PopOutKind) -> Element {
    let app = use_pop_out_app();
    let mut adoption = use_signal(|| {
        let descriptor = read_pop_out_descriptor(&*app.page);
        descriptor.map(|descriptor| PopOutAdoption {
            descriptor,
            seed: None,
        })
    });
    let mut warms = use_signal(|| false);
    let was_warmed = use_hook(|| Rc::new(Cell::new(false)));
    let adopted = adoption.read().is_some();
    use_effect_after_children((adopted, kind), {
        let app = app.clone();
        move |(adopted, kind)| {
            let life = Life::default();
            if !adopted {
                follow_config(&app, &life);
                if !was_warmed.replace(true) && get_surface(*kind).warms_diff_editor {
                    warms.set(true);
                }
                let answer = app.ask(AwaitAdoption {});
                let (window, life) = (app.clone(), life.clone());
                drop(app.start(async move {
                    match answer.await {
                        Ok(Some(answer)) => {
                            window.page.adopt(&answer);
                            if !life.is_over() {
                                adoption.set(Some(answer));
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            tracing::error!(
                                error = error.message,
                                "could not ask what this window becomes"
                            );
                            window.report("adopt", &error);
                        }
                    }
                }));
            }
            life.end_on_drop()
        }
    });
    rsx! {
        if let Some(PopOutAdoption { descriptor, seed }) = adoption() {
            PopOutSurfaceRoot { descriptor, seed }
        } else {
            PopOutWindowFrame { kind,
                div { class: "flex-1 min-h-0", "data-testid": "popout-warm-shell" }
            }
        }
        if warms() {
            PrewarmDiffEditor { on_finish: move |()| warms.set(false) }
        }
    }
}

/// A window of its own: its frame, what it shows, and what every window has.
#[component]
pub fn PopOutSurfaceRoot(
    descriptor: PopOutDescriptor,
    /// What the opener already showed. The surface checks its shape.
    seed: Option<Value>,
) -> Element {
    let app = use_pop_out_app();
    let kind = descriptor.kind();
    let surface = get_surface(kind);
    use_pop_out_bootstrap(&descriptor);

    let task_title = use_task_title(task_of(&descriptor));
    let surface_title = || resolve_surface_title(&descriptor).show();
    let (title, document_title) = if let PopOutDescriptor::ChangesFile(file) = &descriptor {
        let anchor = format_task_anchor(file.task_display_id, &file.task_title);
        (
            Some(format!("{} - {anchor}", file.file_path)),
            Some(surface_title()),
        )
    } else if pop_out_scope(kind) == PopOutScope::Project || kind == PopOutKind::TaskDetail {
        (Some(surface_title()), None)
    } else {
        (task_title, None)
    };
    let request_close = {
        let app = app.clone();
        use_callback(move |()| match surface.request_close {
            Some(request_close) => request_close(&app),
            None => app.close_this_window(),
        })
    };
    app.screens.error_boundary(rsx! {
        PopOutWindowFrame {
            kind,
            title,
            owns_title_bar: surface.owns_title_bar,
            request_close,
            document_title,
            {draw_root(descriptor, seed)}
        }
        {app.screens.toast_container(TOAST_BOTTOM_OFFSET_PX)}
        {app.screens.window_dictation()}
    })
}

fn task_of(descriptor: &PopOutDescriptor) -> Option<&str> {
    match descriptor {
        PopOutDescriptor::Changes(params)
        | PopOutDescriptor::Browser(params)
        | PopOutDescriptor::Shell(params) => Some(&params.task_id),
        PopOutDescriptor::ChangesFile(params) => Some(&params.task_id),
        PopOutDescriptor::TaskDetail(params) => Some(&params.task_id),
        PopOutDescriptor::Stats {}
        | PopOutDescriptor::Monitor {}
        | PopOutDescriptor::KnowledgeGraph {}
        | PopOutDescriptor::CommandTerminal(_)
        | PopOutDescriptor::Workflows(_) => None,
    }
}

/// The name of the task, or of the terminal, that the window is about.
fn use_task_title(task_id: Option<&str>) -> Option<String> {
    let of = task_id
        .filter(|task_id| !task_id.is_empty())
        .map(str::to_owned);
    let task_title = use_shown(&BOARD, of.clone(), |board, task_id| {
        let task_id = task_id.as_ref()?;
        let task = board.tasks.iter().find(|task| task.id == *task_id)?;
        Some(task.title.clone())
    });
    // The language is not in the state, so the name is put together where it is drawn.
    let terminal = use_shown(&SESSIONS, of.clone(), |state, owner| {
        let owner = parse_command_terminal_browser_owner(owner.as_deref()?)?;
        let session =
            find_live_command_terminal_session(&state.sessions, owner.project_id, owner.slot)?;
        Some((
            session.command_terminal_label.clone().flatten(),
            owner.slot.to_owned(),
        ))
    });
    let terminal_title = terminal.map(|(label, slot)| {
        command_terminal_display_name(label.as_deref(), Some(&slot), language())
    });
    terminal_title.or(task_title)
}

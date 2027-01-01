//! The button of a task's header that shows its artifacts: `ArtifactsHeaderButton.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::badges::icon_badge::{IconBadge, IconBadgeKind};
use kangentic_ui_common::controls::header_action_button::HeaderActionButton;
use kangentic_ui_kit::icon::WALLPAPER;

use crate::app::use_task_detail_app;
use crate::elsewhere::DesignerState;

/// While the view is closed, its badge says what the task's Designer does. The open view shows that itself. The tooltip
/// does not explain it, so the button's name does, open or closed.
#[component]
pub fn ArtifactsHeaderButton(
    open: bool,
    ontoggle: EventHandler<()>,
    designer_state: Option<DesignerState>,
) -> Element {
    let (badge, name) = match designer_state {
        Some(DesignerState::Working) => (
            Some(IconBadgeKind::Running),
            t!("Toggle artifacts, Designer working"),
        ),
        Some(DesignerState::Asking | DesignerState::Waiting) => (
            Some(IconBadgeKind::Attention),
            t!("Toggle artifacts, Designer waiting"),
        ),
        None => (None, t!("Toggle artifacts")),
    };
    rsx! {
        div { class: "relative flex-shrink-0",
            HeaderActionButton {
                icon: WALLPAPER,
                onclick: move |_| ontoggle.call(()),
                active: open,
                tip: if open { t!("Hide artifacts") } else { t!("Show artifacts") },
                keys: "taskDetail.toggleArtifacts",
                aria_label: name,
                test_id: "artifacts-view-toggle",
            }
            if let Some(kind) = badge.filter(|_| !open) {
                IconBadge { kind, test_id: "artifacts-designer-state" }
            }
        }
    }
}

/// The same button, which reads the Designer itself, so that a bar around it is not drawn again with it.
#[component]
pub fn TaskArtifactsButton(
    project_id: String,
    task_id: String,
    open: bool,
    ontoggle: EventHandler<()>,
) -> Element {
    let app = use_task_detail_app();
    let designer_state = app.elsewhere.use_designer_state(&project_id, &task_id);
    rsx! {
        ArtifactsHeaderButton { open, ontoggle, designer_state }
    }
}

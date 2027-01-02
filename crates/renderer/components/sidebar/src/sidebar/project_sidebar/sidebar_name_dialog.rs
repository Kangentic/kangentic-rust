use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::project_boards::{
    FIRST_BOARD_NAME, board_name_of, board_name_taken_message, board_with_name,
};
use kangentic_shared_types::ProjectBoardSummary;
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::fields::field::FIELD_CONTROL_CLASS;
use kangentic_ui_common::page::{focus, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{COPY_PLUS, FOLDER_TREE, INFO, SQUARE_KANBAN};
use kangentic_ui_stores::Running;
use kangentic_ui_stores_board::screen::use_effect_on;

/// What is being made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarNameSubject {
    Group,
    /// A board of this project.
    Board {
        project_id: String,
    },
    /// A copy of a board, in the same project.
    Duplicate {
        project_id: String,
        source_board_id: String,
    },
}

impl SidebarNameSubject {
    /// The project a board goes to.
    #[must_use]
    pub fn project_id(&self) -> Option<&str> {
        match self {
            Self::Group => None,
            Self::Board { project_id } | Self::Duplicate { project_id, .. } => Some(project_id),
        }
    }
}

/// What the new board starts from, and the name that a home board nobody named is about to take.
fn note(subject: &SidebarNameSubject, boards: &[ProjectBoardSummary]) -> Option<String> {
    match subject {
        SidebarNameSubject::Group => None,
        SidebarNameSubject::Board { .. } => match boards {
            [only] if only.name.is_none() => Some(t!(
                "Your current board will be called {firstBoardName}.",
                firstBoardName = FIRST_BOARD_NAME
            )),
            _ => None,
        },
        SidebarNameSubject::Duplicate {
            source_board_id, ..
        } => {
            let source = boards.iter().find(|board| board.id == *source_board_id);
            Some(match source.and_then(|board| board.name.as_ref()) {
                Some(name) => t!("Copies the columns from {sourceName}.", sourceName = name),
                None => t!(
                    "Your current board will be {firstBoardName}, and this copies its columns.",
                    firstBoardName = FIRST_BOARD_NAME
                ),
            })
        }
    }
}

/// Names a new group, a new board or a copy of a board.
#[component]
pub fn SidebarNameDialog(
    subject: SidebarNameSubject,
    /// The project's boards today. Empty for a group.
    #[props(default)]
    boards: Vec<ProjectBoardSummary>,
    /// Gets the name. Answers false when it could not be made, which leaves the dialog and the typed name in place.
    oncreate: Callback<String, Running<bool>>,
    onclose: EventHandler<()>,
) -> Element {
    let mut name = use_signal(String::new);
    let mut is_creating = use_signal(|| false);
    let field = use_element_ref();
    use_effect_on((), {
        let field = field.clone();
        move |(): &()| {
            if let Some(field) = field.get() {
                focus(&field);
            }
        }
    });
    let is_group = subject == SidebarNameSubject::Group;
    let has_name = !js::trim(&name.read()).is_empty();
    // While it is being made, the board it makes may be in the list already.
    let taken_by = if is_group || is_creating() || !has_name {
        None
    } else {
        board_with_name(&boards, &name.read(), None)
    };
    let error = taken_by.map(|board| board_name_taken_message(board_name_of(board)).show());
    let cannot_create = !has_name || is_creating() || error.is_some();
    let create = use_callback(move |()| {
        if cannot_create || *is_creating.peek() {
            return;
        }
        let trimmed = js::trim(&name.peek()).to_owned();
        is_creating.set(true);
        let created = oncreate.call(trimmed);
        spawn(async move {
            if created.await {
                onclose.call(());
            } else {
                is_creating.set(false);
            }
        });
    });
    let (title, icon) = match subject {
        SidebarNameSubject::Group => (t!("New group"), FOLDER_TREE),
        SidebarNameSubject::Board { .. } => (t!("New board"), SQUARE_KANBAN),
        SidebarNameSubject::Duplicate { .. } => (t!("Duplicate board"), COPY_PLUS),
    };
    let field_name = if is_group {
        t!("Group name")
    } else {
        t!("Board name")
    };
    let note = note(&subject, &boards).filter(|_| error.is_none());
    rsx! {
        BaseDialog {
            title: rsx! { {title} },
            icon: rsx! { Icon { icon, size: 16.0, class: "text-fg-muted" } },
            onclose,
            save: DialogSaveAction { onsave: create, disabled: cannot_create },
            test_id: "sidebar-name-dialog",
            div { class: "space-y-3",
                input {
                    onmounted: move |event| field.keep(&event),
                    r#type: "text",
                    value: "{name}",
                    maxlength: "60",
                    oninput: move |event| name.set(event.value()),
                    onkeydown: move |event| {
                        // The Enter that ends the writing of a word with an input method is that word's.
                        if event.key() == Key::Enter && !event.is_composing() {
                            event.prevent_default();
                            create.call(());
                        }
                    },
                    placeholder: field_name.clone(),
                    "aria-label": field_name,
                    class: FIELD_CONTROL_CLASS,
                    "data-testid": "sidebar-name-input",
                }
                if let Some(error) = error {
                    p { class: "text-sm text-warning", "data-testid": "sidebar-name-error", {error} }
                }
                if let Some(note) = note {
                    div {
                        class: "flex items-center gap-2 px-3 py-2 rounded bg-surface/60 border border-edge/50",
                        "data-testid": "sidebar-name-note",
                        Icon { icon: INFO, size: 14.0, class: "flex-shrink-0 text-fg-faint" }
                        span { class: "text-sm text-fg-muted", {note} }
                    }
                }
                div { class: "flex justify-end gap-2 pt-1",
                    button {
                        r#type: "button",
                        onclick: move |_| onclose.call(()),
                        "data-testid": "sidebar-name-cancel",
                        class: "px-3 py-1.5 text-sm text-fg-muted hover:text-fg rounded hover:bg-surface-hover",
                        {t!("Cancel")}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| create.call(()),
                        disabled: cannot_create,
                        class: "px-3 py-1.5 text-sm rounded bg-accent text-accent-on disabled:opacity-40 disabled:pointer-events-none",
                        "data-testid": "sidebar-name-confirm",
                        {t!("Create")}
                    }
                }
            }
        }
    }
}

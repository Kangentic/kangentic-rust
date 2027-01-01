use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogSaveAction};
use kangentic_ui_common::fields::field::FIELD_CONTROL_CLASS;
use kangentic_ui_common::page::{focus, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::FOLDER_TREE;
use kangentic_ui_stores::Running;
use kangentic_ui_stores_board::screen::use_effect_on;

/// Names a new group.
#[component]
pub fn SidebarNameDialog(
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
    let cannot_create = js::trim(&name.read()).is_empty() || is_creating();
    let create = use_callback(move |()| {
        let trimmed = js::trim(&name.peek()).to_owned();
        if trimmed.is_empty() || *is_creating.peek() {
            return;
        }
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
    rsx! {
        BaseDialog {
            title: rsx! { {t!("New group")} },
            icon: rsx! { Icon { icon: FOLDER_TREE, size: 16.0, class: "text-fg-muted" } },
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
                    placeholder: t!("Group name"),
                    "aria-label": t!("Group name"),
                    class: FIELD_CONTROL_CLASS,
                    "data-testid": "sidebar-name-input",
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

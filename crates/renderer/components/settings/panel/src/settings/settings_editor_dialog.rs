use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::dialogs::base_dialog::{
    BaseDialog, DialogFooterActions, DialogSaveAction,
};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::dialogs::dialog_maximize::{
    MaximizeToggleButton, MaximizedDialogLayout, maximized_dialog_layout,
};
use kangentic_ui_common::outside::{KeybindingOptions, use_outside};
use kangentic_ui_common::overlays::portal::Portal;

/// A dialog over the settings that edits one long text. It asks before it loses a change.
#[component]
pub fn SettingsEditorDialog(
    #[props(into)] title: String,
    icon: Element,
    #[props(into)] discard_message: String,
    /// Whether there is something to lose.
    dirty: bool,
    onsave: EventHandler<()>,
    onclose: EventHandler<()>,
    #[props(into)] test_id: String,
    children: Element,
) -> Element {
    let mut is_maximized = use_signal(|| false);
    let mut asks_to_discard = use_signal(|| false);
    let toggle_maximized = use_callback(move |()| is_maximized.toggle());
    let save_and_close = use_callback(move |()| {
        onsave.call(());
        onclose.call(());
    });
    // Whether it may close now.
    let close_attempt = use_callback(move |()| {
        if *asks_to_discard.peek() {
            return false;
        }
        if dirty {
            asks_to_discard.set(true);
        }
        !dirty
    });
    let outside = use_outside();
    let options = KeybindingOptions {
        enabled: true,
        capture: true,
        on_document: false,
    };
    let maximize = use_callback(move |_| toggle_maximized.call(()));
    let close = use_callback(move |_| {
        if close_attempt.call(()) {
            onclose.call(());
        }
    });
    outside.use_keybinding("panel.maximize", options, maximize);
    outside.use_keybinding("panel.close", options, close);
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| {
                let MaximizedDialogLayout {
                    dialog_class,
                    backdrop_position_class,
                    backdrop_class,
                    content_radius_class,
                } = maximized_dialog_layout(is_maximized(), "w-[840px] max-w-[90vw] h-[80vh]");
                rsx! {
                    div { "data-settings-layer": "true", ..portal,
                        BaseDialog {
                            onclose,
                            oncloserequest: close_attempt,
                            onheaderdoubleclick: toggle_maximized,
                            title: rsx! { {title.clone()} },
                            icon: icon.clone(),
                            header_right: rsx! {
                                MaximizeToggleButton { is_maximized: is_maximized(), ontoggle: toggle_maximized }
                            },
                            class: dialog_class,
                            backdrop_position_class,
                            backdrop_class,
                            content_radius_class,
                            z_index: "z-[60]",
                            body_class: "flex min-h-0 flex-1 flex-col",
                            test_id: "{test_id}-dialog",
                            save: DialogSaveAction { onsave: save_and_close, disabled: false },
                            footer: rsx! {
                                DialogFooterActions {
                                    oncancel: onclose,
                                    onconfirm: save_and_close,
                                    confirm_label: t!("Save"),
                                    cancel_test_id: "{test_id}-dialog-cancel",
                                    confirm_test_id: "{test_id}-dialog-save",
                                }
                            },
                            {children.clone()}
                        }
                        if asks_to_discard() {
                            ConfirmDialog {
                                title: t!("Discard unsaved changes?"),
                                variant: ConfirmVariant::Warning,
                                confirm_label: t!("Discard"),
                                cancel_label: t!("Keep editing"),
                                message: discard_message.clone(),
                                onconfirm: move |_| {
                                    asks_to_discard.set(false);
                                    onclose.call(());
                                },
                                oncancel: move |()| asks_to_discard.set(false),
                            }
                        }
                    }
                }
            },
        }
    }
}

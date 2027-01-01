//! The keys of a task window. They come before the terminal gets them.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef};
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, Shortcuts, use_keybinding};
use kangentic_ui_hooks::input::{InputEvent, InputKind, InputTarget};
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_task_detail::ColumnStepDirection;
use kangentic_ui_utils_board::input::keybindings::ComboEvent;
use wasm_bindgen::JsCast;

use crate::app::use_windows_app;
use crate::dnd::snap_zones::SnapDirection;

/// Which keys the window takes now.
#[derive(Debug, Clone, Copy)]
#[expect(clippy::struct_excessive_bools, reason = "one for each key")]
pub(super) struct TakenKeys {
    /// The window is in front, and nothing over it takes the keys. The others need this one too.
    pub(super) any: bool,
    pub(super) save: bool,
    pub(super) browser: bool,
    pub(super) changes: bool,
    pub(super) shell: bool,
    pub(super) description: bool,
    pub(super) column_step: bool,
    pub(super) snap: bool,
}

/// What the keys do.
#[derive(Clone)]
pub(super) struct KeyActions {
    pub(super) toggle_maximized: Callback<()>,
    pub(super) close: Callback<()>,
    pub(super) save: Callback<()>,
    pub(super) toggle_browser: Callback<()>,
    pub(super) toggle_artifacts: Callback<()>,
    pub(super) toggle_changes: Callback<()>,
    pub(super) toggle_shell: Callback<()>,
    pub(super) toggle_description: Callback<()>,
    pub(super) step_column: Callback<ColumnStepDirection>,
    pub(super) snap: Callback<SnapDirection>,
}

type When = Rc<dyn Fn(&dyn InputEvent) -> bool>;

/// Runs `action` for the shortcut `id`, while `enabled` says so and `when` agrees.
fn use_key<Of: Copy + 'static>(
    id: &'static str,
    action: Callback<Of>,
    of: Of,
    enabled: bool,
    ignores_repeats: bool,
    when: Option<When>,
) {
    let screens = use_hook(Screens::here);
    let run = move |event: &dyn InputEvent| {
        // Asked here and not in `when`: the key is taken by now, so a held one never reaches the terminal.
        if ignores_repeats && event.is_repeat() {
            return;
        }
        let _screens = screens.enter();
        action.call(of);
    };
    let options = KeybindingOptions {
        capture: true,
        enabled,
        when,
        ..KeybindingOptions::default()
    };
    use_keybinding(id, run, options);
}

pub(super) fn use_task_window_keys(taken: TakenKeys, actions: &KeyActions, title_bar: &ElementRef) {
    let app = use_windows_app();
    let key = |id, action, enabled| use_key(id, action, (), taken.any && enabled, false, None);
    key("panel.maximize", actions.toggle_maximized, true);
    key("panel.close", actions.close, true);
    // The middle button by default. It counts on this window's own title bar, and a key counts anywhere.
    let title_bar = title_bar.clone();
    let on_title_bar: When = Rc::new(move |event| {
        let is_key = matches!(event.input(), ComboEvent::Key(_));
        is_key || title_bar.contains(event.page_event().and_then(page::target_node).as_ref())
    });
    use_key(
        "panel.closeViaHeaderClick",
        actions.close,
        (),
        taken.any,
        false,
        Some(on_title_bar),
    );
    // It listens before every dialog does, so it leaves the key to the one that is open.
    let no_overlay: When = Rc::new(move |_| !app.overlays.is_any_overlay_open());
    use_key(
        "taskDetail.save",
        actions.save,
        (),
        taken.any && taken.save,
        true,
        Some(no_overlay),
    );
    key(
        "taskDetail.toggleBrowser",
        actions.toggle_browser,
        taken.browser,
    );
    key("taskDetail.toggleArtifacts", actions.toggle_artifacts, true);
    key(
        "taskDetail.toggleChanges",
        actions.toggle_changes,
        taken.changes,
    );
    key("taskDetail.toggleShell", actions.toggle_shell, taken.shell);
    key(
        "taskDetail.toggleDescription",
        actions.toggle_description,
        taken.description,
    );
    for (id, direction) in [
        ("taskDetail.moveColumnLeft", ColumnStepDirection::Left),
        ("taskDetail.moveColumnRight", ColumnStepDirection::Right),
    ] {
        let not_in_field: When = Rc::new(|event| !event.page_event().is_some_and(is_in_text_field));
        let enabled = taken.any && taken.column_step;
        use_key(
            id,
            actions.step_column,
            direction,
            enabled,
            true,
            Some(not_in_field),
        );
    }
    for (id, direction) in [
        ("window.snapLeft", SnapDirection::Left),
        ("window.snapRight", SnapDirection::Right),
        ("window.snapUp", SnapDirection::Up),
        ("window.snapDown", SnapDirection::Down),
    ] {
        use_key(
            id,
            actions.snap,
            direction,
            taken.any && taken.snap,
            false,
            None,
        );
    }
}

/// Whether the key goes to a field that has a use for it. The one that a terminal listens with has none.
fn is_in_text_field(event: &web_sys::Event) -> bool {
    let target = event.target();
    let Some(field) = target.and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return false;
    };
    !field.class_list().contains("xterm-helper-textarea")
        && (field.is_content_editable()
            || matches!(field.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"))
}

/// Calls `close` for each Escape that nothing in the window took: the terminal keeps the ones it gets.
pub(super) fn use_escape(is_taken: bool, close: Callback<()>) {
    let app = use_windows_app();
    let shortcuts = use_context::<Shortcuts>();
    let screens = use_hook(Screens::here);
    use_effect_on(is_taken, move |is_taken| {
        is_taken.then(|| {
            let run = move |event: &dyn InputEvent| {
                let is_escape =
                    matches!(event.input(), ComboEvent::Key(key) if key.key == "Escape");
                // A dialog over the window takes the key alone.
                if !is_escape || app.overlays.is_any_overlay_open() {
                    return;
                }
                let _screens = screens.enter();
                close.call(());
            };
            shortcuts.page.listen(
                InputTarget::Document,
                InputKind::KeyDown,
                false,
                Rc::new(run),
            )
        })
    });
}

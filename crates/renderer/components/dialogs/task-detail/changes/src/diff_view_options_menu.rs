//! How a diff is shown, as a menu: `DiffViewOptionsMenu.tsx`. The toolbar of a file has it, and that of the panel while
//! no file is open.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::ConfigPatch;
use kangentic_ui_common::controls::kebab_menu::{
    KebabMenu, KebabMenuCheckItem, KebabMenuDivider, KebabMenuItem,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{SETTINGS, SLIDERS_HORIZONTAL};
use serde_json::{Map, Value};

use crate::app::{ChangesApp, use_changes_app};

/// The look of a button in the toolbar of a diff. `active` is for one that is on.
#[must_use]
pub fn diff_toolbar_button_class(active: bool) -> &'static str {
    if active {
        "p-1.5 rounded transition active:scale-90 bg-surface-raised text-fg"
    } else {
        "p-1.5 rounded transition active:scale-90 text-fg-muted hover:text-fg hover:bg-surface-hover"
    }
}

/// Whether each line says who wrote it. It is kept for the open file and never saved.
#[derive(Clone, PartialEq)]
pub struct BlameToggle {
    pub on: bool,
    pub unavailable: bool,
    pub ontoggle: Callback<()>,
}

/// Saves one setting. Nobody waits for the answer.
pub(crate) fn save_setting(app: &ChangesApp, key: &str, value: impl Into<Value>) {
    let patch = Map::from_iter([(key.to_owned(), value.into())]);
    drop(app.configs.update_config(ConfigPatch(patch)));
}

/// Without `blame` there is no file whose lines someone wrote.
#[component]
pub fn DiffViewOptionsMenu(blame: Option<BlameToggle>) -> Element {
    let app = use_changes_app();
    let (ignores_whitespace, collapses_unchanged, wraps_lines, is_inline_when_narrow) =
        use_store(app.configs.store(), |state| {
            let config = &state.config;
            (
                config.diff_ignore_whitespace,
                config.diff_collapse_unchanged,
                config.diff_wrap_lines,
                config.diff_use_inline_when_narrow,
            )
        });
    let save = {
        let app = app.clone();
        use_callback(move |(key, value): (&'static str, bool)| save_setting(&app, key, value))
    };
    let open_settings = use_callback(move |()| {
        app.configs
            .set(|state| state.set_last_settings_tab("changes"));
        app.configs.set_settings_open(true);
    });
    rsx! {
        KebabMenu {
            icon: rsx! {
                Icon { icon: SLIDERS_HORIZONTAL, size: 16.0 }
            },
            label: t!("View options"),
            trigger_class: diff_toolbar_button_class(false),
            trigger_test_id: "diff-view-options",
            menu_test_id: "diff-view-options-menu",
            draw: move |close: Callback<()>| rsx! {
                KebabMenuCheckItem {
                    label: t!("Ignore whitespace"),
                    checked: ignores_whitespace,
                    onchange: move |()| save.call(("diffIgnoreWhitespace", !ignores_whitespace)),
                    test_id: "diff-ignore-whitespace",
                }
                KebabMenuCheckItem {
                    label: t!("Collapse unchanged"),
                    checked: collapses_unchanged,
                    onchange: move |()| save.call(("diffCollapseUnchanged", !collapses_unchanged)),
                    test_id: "diff-collapse-unchanged",
                }
                KebabMenuCheckItem {
                    label: t!("Wrap long lines"),
                    checked: wraps_lines,
                    onchange: move |()| save.call(("diffWrapLines", !wraps_lines)),
                    test_id: "diff-wrap-lines",
                }
                KebabMenuCheckItem {
                    label: t!("Inline when narrow"),
                    checked: is_inline_when_narrow,
                    onchange: move |()| save.call(("diffUseInlineWhenNarrow", !is_inline_when_narrow)),
                    test_id: "diff-inline-when-narrow",
                }
                if let Some(blame) = blame.clone() {
                    KebabMenuDivider {}
                    KebabMenuCheckItem {
                        label: t!("Show blame"),
                        checked: blame.on,
                        disabled: blame.unavailable,
                        disabled_reason: t!("Blame is unavailable for this file"),
                        onchange: move |()| blame.ontoggle.call(()),
                        test_id: "diff-blame-toggle",
                    }
                }
                KebabMenuDivider {}
                KebabMenuItem {
                    icon: rsx! {
                        Icon { icon: SETTINGS, size: 12.0 }
                    },
                    label: t!("Open settings"),
                    onclick: move |_| {
                        open_settings.call(());
                        close.call(());
                    },
                    test_id: "diff-open-settings",
                }
            },
        }
    }
}

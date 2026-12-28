//! The browser beside a task: `BrowserTab.tsx`.

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::browser::ClearStorage;
use kangentic_i18n::t;
use kangentic_shared_types::AppConfig;
use kangentic_ui_backlog::asking::{Show as _, ask, go_on};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_kit::icon::{ERASER, GLOBE, LOADER_CIRCLE, TRASH_2};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardRow, SettingsCard};
use kangentic_ui_settings_panel::settings::shared::SettingTextInput;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

use crate::tile::{change, glyph, ids, saves, tile};
use crate::toast::failure_toast;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClearState {
    Idle,
    Confirming,
    Clearing,
}

#[component]
pub fn BrowserTab(config: Shared<AppConfig>) -> Element {
    let core = use_core();
    let toasts = use_stats_accounts_app().toasts.clone();
    let update_project = use_scoped_update(SettingScope::Project);
    let browser = config.browser.clone().unwrap_or_default();
    let enabled = browser.enabled != Some(false);
    let mut clear_state = use_signal(|| ClearState::Idle);
    let is_clearing = clear_state() == ClearState::Clearing;
    let clear = move |_| {
        clear_state.set(ClearState::Clearing);
        let (core, toasts) = (core.clone(), toasts.clone());
        drop(go_on(async move {
            let toast = match ask(&core, ClearStorage {}).await {
                Ok(()) => NewToast::timed(
                    ToastVariant::Success,
                    t!("Browser data cleared"),
                    t!("Reload the Kangentic browser to apply."),
                ),
                Err(error) => failure_toast(t!("Couldn't clear browser data"), &error),
            };
            toasts.add_toast(toast);
            clear_state.show(ClearState::Idle);
        }));
    };
    rsx! {
        div { class: "space-y-4",
            {tile!(SettingsCard, "browser.enabled", {
                icon: glyph(GLOBE),
                search_ids: ids(["browser.defaultUrl"]),
                checked: enabled,
                onchange: saves(update_project, "browser.enabled"),
                if enabled {
                    {tile!(CardRow, "browser.defaultUrl", {
                        SettingTextInput {
                            value: browser.default_url.unwrap_or_default(),
                            oncommit: move |next: String| {
                                let next = kangentic_shared_domain::js::trim(&next);
                                update_project.save(change("browser.defaultUrl", next));
                            },
                            placeholder: "http://localhost:5173",
                            aria_label: t!("Default Kangentic browser URL"),
                            class: "placeholder-fg-faint",
                        }
                    })}
                }
            })}
            SettingsCard {
                icon: glyph(ERASER),
                label: t!("Browser data"),
                description: t!("Cookies and storage the Kangentic browser keeps."),
                search_ids: ids(["browser.clearStorage"]),
                {tile!(CardRow, "browser.clearStorage", {
                    button {
                        r#type: "button",
                        onclick: move |_| clear_state.set(ClearState::Confirming),
                        disabled: clear_state() != ClearState::Idle,
                        "data-testid": "browser-clear-storage",
                        class: "inline-flex w-fit items-center gap-2 px-3 py-1.5 text-xs rounded border border-red-500/40 text-red-400 hover:bg-red-500/10 hover:border-red-500/60 disabled:opacity-50 disabled:cursor-not-allowed transition-colors",
                        if is_clearing {
                            Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin" }
                        } else {
                            Icon { icon: TRASH_2, size: 14.0 }
                        }
                        span { if is_clearing { {t!("Clearing...")} } else { {t!("Clear data")} } }
                    }
                })}
            }
            if clear_state() == ClearState::Confirming {
                ConfirmDialog {
                    title: t!("Clear browser data?"),
                    variant: ConfirmVariant::Danger,
                    confirm_label: t!("Clear data"),
                    message: rsx! {
                        p { {t!("This wipes cookies, localStorage, IndexedDB, service workers, and HTTP/auth caches for the Kangentic browser across all tasks and projects. You will be signed out of any sites.")} }
                        p { {t!("Saved URLs (per-task overrides and the project default) are kept.")} }
                    },
                    onconfirm: clear,
                    oncancel: move |()| clear_state.set(ClearState::Idle),
                }
            }
        }
    }
}

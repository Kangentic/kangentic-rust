//! How many changes the design guide has, and the way into it: `DesignGuideCard.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::design_guide::DEFAULT_DESIGN_GUIDE_RULES;
use kangentic_shared_content::artifacts::design_guide_changes::guide_diff;
use kangentic_shared_types::{ArtifactsConfig, DesignGuideEdit};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::capitalize_first_word;
use kangentic_ui_kit::icon::NOTEBOOK_PEN;
use kangentic_ui_stats_accounts::app::{StatsAccountsApp, use_stats_accounts_app};
use kangentic_ui_stats_accounts::settings::settings_card::{CardTile, SettingsCard};

use crate::design_guide_dialog::DesignGuideDialog;
use crate::prompt_setting_field::{PromptExpandButton, ResetToDefaultPill};
use crate::tile::{glyph, tile};

/// How long ago a change was made, as a text of its own.
pub(crate) fn age_of(app: &StatsAccountsApp, at: &str) -> String {
    let now = app.window.now() as f64;
    capitalize_first_word(&LocalTime::at(now).format_time_ago(at))
}

#[component]
pub fn DesignGuideCard(artifacts: Option<ArtifactsConfig>, onsave: Callback<DesignGuideEdit>) -> Element {
    let app = use_stats_accounts_app();
    let mut expanded = use_signal(|| false);
    let mut confirm_reset = use_signal(|| false);
    // One entry that a hand edit broke takes the others with it when the settings are read. The original drops only it.
    let stored = artifacts.and_then(|artifacts| artifacts.design_guide_changes);
    let stored = Rc::new(stored.unwrap_or_default());
    let entries = guide_diff(&DEFAULT_DESIGN_GUIDE_RULES, &stored);
    let count = entries.len();
    let latest = entries.iter().filter_map(|entry| entry.at.as_deref()).max();
    let summary = if count == 0 {
        t!("No changes")
    } else {
        t!("{count, plural, one {# change} other {# changes}}", count = count)
    };
    let age = latest.map(|latest| age_of(&app, latest));
    rsx! {
        {tile!(SettingsCard, "artifacts.designGuide", {
            icon: glyph(NOTEBOOK_PEN),
            test_id: "settings-card-design-guide",
            header_action: rsx! {
                PromptExpandButton { test_id: "design-guide", onclick: move |()| expanded.set(true) }
            },
            CardTile {
                div {
                    class: "flex min-h-[22px] items-baseline gap-2 leading-[22px]",
                    "data-testid": "design-guide-summary",
                    span { class: "text-sm font-medium leading-[22px] text-fg", {summary} }
                    if let Some(age) = age {
                        span { class: "text-xs leading-[22px] text-fg-muted", {age} }
                    }
                }
                if count > 0 {
                    div { class: "flex items-center justify-end",
                        ResetToDefaultPill {
                            onclick: move |()| confirm_reset.set(true),
                            test_id: "design-guide-reset",
                        }
                    }
                }
            }
        })}
        if expanded() {
            DesignGuideDialog {
                stored: stored.to_vec(),
                onsave,
                onclose: move |()| expanded.set(false),
            }
        }
        if confirm_reset() {
            ConfirmDialog {
                title: t!("Reset the design guide?"),
                message: rsx! { {t!(
                    "{count, plural, one {This removes your change to it.} other {This removes your # changes to it.}}",
                    count = count
                )} },
                variant: ConfirmVariant::Danger,
                confirm_label: t!("Reset"),
                test_id: "design-guide-reset-confirm",
                onconfirm: move |_| {
                    confirm_reset.set(false);
                    onsave.call(DesignGuideEdit { opened: stored.to_vec(), changes: Vec::new() });
                },
                oncancel: move |()| confirm_reset.set(false),
            }
        }
    }
}

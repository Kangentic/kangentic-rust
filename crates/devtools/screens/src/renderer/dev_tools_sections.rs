//! The two cards a development build has at the end of the Developer tab: the switches of the inspection server, and
//! buttons that open what a development session never gets to by itself.
//!
//! Their texts are plain English in the original too, which has no catalog for the developer tools.

use dioxus::prelude::*;
use kangentic_shared_types::{
    Announcement, AnnouncementArchiveEntry, AnnouncementLink, AnnouncementSection, AppConfig,
    ConfigPatch, DOCS_GETTING_STARTED_URL, DOCS_MOBILE_URL, UpdateBlockedInfo, UpdatePhase,
    UpdateStatus,
};
use kangentic_ui_common::fields::setting_text::{SETTING_DESCRIPTION_CLASS, SETTING_LABEL_CLASS};
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{COMPASS, IconData, MEGAPHONE, SPARKLES, WRENCH};
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardTile, CardToggleRow, SettingsCard};
use kangentic_ui_stores_board::screen::Screens;
use serde_json::{Map, json};

use super::lag_recorder::iso;
use crate::actions::use_dev_actions;
use crate::icons::network;

const FIXTURE_RELEASE_NOTES: &str = "## Breaking changes

- The Repository folder import source is removed. Add a Script source in its place.

## Features

- **Updates page** - see what changed and restart to update from one place.
- **Faster board load** - the initial swimlane render is now [twice as fast](https://github.com/Kangentic/kangentic).

## Fixes

- Fixed a crash when opening an empty board.
- `Escape` now closes the Updates page like every other page.
- One.
- Two.
- Three.
- Four.
- Five.

## Other

- Docs and tests caught up with the release.
";

const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// What the updater can say. It runs in a packaged build only, so a development session never sees one of these.
/// The next real status takes the place of what a button showed.
fn dev_update_states(now: f64) -> [(&'static str, UpdateStatus); 6] {
    let status = |phase| UpdateStatus {
        phase,
        password_required: false,
        supported: true,
        version: None,
        release_notes: None,
        release_date: None,
        last_checked_at: None,
        waiting_agent_count: None,
        blocked: None,
    };
    let release = |phase| UpdateStatus {
        version: Some("99.0.0".to_owned()),
        release_notes: Some(FIXTURE_RELEASE_NOTES.to_owned()),
        ..status(phase)
    };
    let ready = UpdateStatus {
        release_date: Some(iso(now)),
        ..release(UpdatePhase::Ready)
    };
    let blocked = UpdateBlockedInfo {
        message: "No graphical password prompt, such as pkexec, is installed.".to_owned(),
        install_command: Some(
            "sudo apt install /home/dev/.cache/kangentic-updater/pending/kangentic_99.0.0_amd64.deb"
                .to_owned(),
        ),
        download_url: None,
    };
    [
        ("Checking", status(UpdatePhase::Checking)),
        ("Ready", ready.clone()),
        (
            "Ready, password",
            UpdateStatus {
                password_required: true,
                ..ready
            },
        ),
        (
            "Waiting",
            UpdateStatus {
                waiting_agent_count: Some(2.into()),
                ..release(UpdatePhase::Waiting)
            },
        ),
        (
            "Blocked",
            UpdateStatus {
                password_required: true,
                blocked: Some(blocked),
                ..release(UpdatePhase::Blocked)
            },
        ),
        (
            "Up to date",
            UpdateStatus {
                last_checked_at: Some(iso(now)),
                ..status(UpdatePhase::UpToDate)
            },
        ),
    ]
}

/// Two announcements nobody read, and one the feed no longer has. Their ids carry the time, so each click brings
/// unread ones.
fn announcement_history_fixture(now: f64) -> Vec<AnnouncementArchiveEntry> {
    let days_ago = |days: f64| iso(now - days * DAY_MS);
    let link = |label: &str, url: &str, qr| AnnouncementLink {
        label: label.to_owned(),
        url: url.to_owned(),
        qr,
    };
    let announcement = |name: &str, title: &str, body: &str, days: f64| Announcement {
        id: format!("dev-fixture-{name}-{now}"),
        title: title.to_owned(),
        body: body.to_owned(),
        links: Vec::new(),
        sections: None,
        min_version: None,
        max_version: None,
        platforms: None,
        published_at: Some(days_ago(days)),
        expires_at: None,
        priority: None,
    };
    let headline = Announcement {
        sections: Some(vec![
            AnnouncementSection {
                heading: Some("Get the app".to_owned()),
                body: None,
                links: Some(vec![
                    link(
                        "App Store (iPhone)",
                        "https://apps.apple.com/app/kangentic/id6794952339",
                        Some(true),
                    ),
                    link(
                        "Google Play (Android)",
                        "https://play.google.com/store/apps/details?id=com.kangentic.mobile",
                        Some(true),
                    ),
                ]),
            },
            AnnouncementSection {
                heading: Some("After installing: pair your desktop".to_owned()),
                body: Some("Turn on **Mobile bridge** in Settings > Mobile Devices, click **Pair a device**, and scan the code it shows with the app.".to_owned()),
                links: Some(vec![link("Kangentic Mobile docs", DOCS_MOBILE_URL, None)]),
            },
        ]),
        priority: Some(5.into()),
        ..announcement(
            "headline",
            "Kangentic Mobile is live on iOS and Android",
            "Check on your agents, answer their prompts, and review diffs from your phone. Scan a code below with your phone's camera to open its store listing.",
            2.0,
        )
    };
    let secondary = Announcement {
        links: vec![link("Read the docs", DOCS_GETTING_STARTED_URL, None)],
        ..announcement(
            "secondary",
            "Agent Monitor now spans every project",
            "One view over every running agent on this machine, not just the open project.",
            16.0,
        )
    };
    let retired = announcement(
        "retired",
        "Command Terminal: multiple terminals, tiled and persistent",
        "Expired upstream, kept by the local archive. Proves history outlives the feed.",
        120.0,
    );
    let entry = |announcement, days, read_at| AnnouncementArchiveEntry {
        announcement,
        first_seen_at: days_ago(days),
        read_at,
    };
    vec![
        entry(headline, 2.0, None),
        entry(secondary, 16.0, None),
        entry(retired, 120.0, Some(days_ago(119.0))),
    ]
}

/// `Date.now()`. A test runs natively, where there is no page and it is 1970.
fn now() -> f64 {
    page::window().map_or(0.0, |_| js_sys::Date::now())
}

/// What a button opens, and the button.
#[component]
fn ActionRow(
    icon: IconData,
    #[props(into)] title: String,
    description: &'static str,
    /// Why the button is off. A tooltip could not say it: nothing can point at a button that is off.
    note: Option<&'static str>,
    label: &'static str,
    onclick: Callback,
    #[props(into)] test_id: String,
    #[props(default)] disabled: bool,
) -> Element {
    let look = if disabled {
        "opacity-40 cursor-not-allowed"
    } else {
        "hover:border-accent/50 hover:bg-accent/10 hover:text-fg"
    };
    rsx! {
        CardTile { class: "flex items-center justify-between gap-3",
            div { class: "min-w-0",
                div { class: SETTING_LABEL_CLASS, "{title}" }
                div { class: SETTING_DESCRIPTION_CLASS, "{description}" }
                if let Some(note) = note {
                    div { class: "mt-1 text-xs text-fg-faint", "{note}" }
                }
            }
            button {
                r#type: "button",
                onclick: move |_| onclick.call(()),
                disabled,
                "data-testid": test_id,
                class: "inline-flex flex-shrink-0 items-center gap-1.5 rounded-md border border-edge/60 bg-surface-inset/40 px-2.5 py-1 text-xs font-medium text-fg-secondary transition-colors {look}",
                Icon { icon, size: 13.0 }
                "{label}"
            }
        }
    }
}

/// Only a development build draws it, so a switch nobody touched is on.
#[component]
pub fn DevToolsSections(global_config: AppConfig) -> Element {
    let actions = use_dev_actions();
    let update_global = use_scoped_update(SettingScope::Global);
    let save = use_callback(move |(name, value): (&'static str, bool)| {
        let patch = Map::from_iter([("developer".to_owned(), json!({ name: value }))]);
        update_global.save(ConfigPatch(patch));
    });
    let current_project = use_store(actions.projects(), |state| state.current_project.clone());
    let has_project = current_project.is_some();
    // The original takes the time of its dates when the program starts, and here it is when the tab opens.
    let update_states = use_hook(|| dev_update_states(now()));

    let developer = global_config.developer.unwrap_or_default();
    let inspection_enabled = developer.preview_inspection_server.unwrap_or(true);
    let eval_enabled = developer.preview_eval_enabled.unwrap_or(true);
    let stall_profiler_enabled = developer.stall_profiler.unwrap_or(true);

    let shows = actions.clone();
    let show_update = use_callback(move |status: UpdateStatus| shows.show_update(status));
    let seeds = actions.clone();
    let seed_feed =
        use_callback(move |()| seeds.receive_announcements(announcement_history_fixture(now())));
    let restart = use_callback(move |()| {
        let Some(project) = actions.current_project() else {
            return;
        };
        let actions = actions.clone();
        // The checklist opens after the reset has landed. It reads where it starts from as it opens, and keeps
        // the first one it read. The settings can be closed by then.
        let reset = actions.reset_onboarding(&project.id);
        Screens::here().spawn(async move {
            match reset.await {
                Ok(()) => actions.open_onboarding_checklist(),
                Err(error) => {
                    let name = error.name.as_deref().unwrap_or("Error");
                    tracing::warn!("[DEV] Onboarding reset failed: {name}: {}", error.message);
                }
            }
        });
    });

    let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(|&id| id.to_owned()).collect() };
    let inspection = setting_props!("developer.previewInspectionServer");
    let eval = setting_props!("developer.previewEvalEnabled");
    let profiler = setting_props!("developer.stallProfiler");
    rsx! {
        SettingsCard {
            icon: rsx! { Icon { icon: network(), size: 16.0 } },
            label: "Dev inspection bridge",
            description: "The localhost bridge behind the devtools MCP tools.",
            search_ids: ids(&[inspection.search_id, eval.search_id, profiler.search_id]),
            CardToggleRow {
                search_id: inspection.search_id,
                label: inspection.label,
                description: inspection.description,
                checked: inspection_enabled,
                onchange: move |value| save.call(("previewInspectionServer", value)),
            }
            CardToggleRow {
                search_id: eval.search_id,
                label: eval.label,
                description: eval.description,
                checked: eval_enabled,
                onchange: move |value| save.call(("previewEvalEnabled", value)),
            }
            CardToggleRow {
                search_id: profiler.search_id,
                label: profiler.label,
                description: profiler.description,
                checked: stall_profiler_enabled,
                onchange: move |value| save.call(("stallProfiler", value)),
            }
        }
        SettingsCard {
            icon: rsx! { Icon { icon: WRENCH, size: 16.0 } },
            label: "Dev triggers",
            description: "Open the surfaces a dev session cannot reach on its own.",
            search_ids: ids(&["developer.devTriggers"]),
            for (label , status) in update_states {
                ActionRow {
                    key: "{label}",
                    icon: SPARKLES,
                    title: "Update: {label}",
                    description: "Push this updater status into the store and open the Updates page.",
                    label: "Show",
                    test_id: format!(
                        "dev-trigger-update-{}{}",
                        status.phase.as_str(),
                        if status.password_required { "-password" } else { "" },
                    ),
                    onclick: move |()| show_update.call(status.clone()),
                }
            }
            // The app reads the real feed ten seconds after it starts and then every four hours. What this shows is
            // not kept: the next reading takes its place.
            ActionRow {
                icon: MEGAPHONE,
                title: "Announcements Feed",
                description: "Push two unread announcements plus an expired one, so the News badge on the rail and the Announcements page have something to show without waiting on the 4-hour poll. Not persisted: a resync or the next real poll replaces it.",
                label: "Seed feed",
                test_id: "dev-trigger-announcements-feed",
                onclick: seed_feed,
            }
            ActionRow {
                icon: COMPASS,
                title: "Onboarding Checklist",
                description: "Restart the welcome checklist for the current project from step one. Clears its recorded progress; steps that read live board state stay ticked while those tasks exist.",
                note: (!has_project).then_some("Open a project first - the checklist runs against the current one."),
                label: "Restart checklist",
                test_id: "dev-trigger-onboarding-checklist",
                disabled: !has_project,
                onclick: restart,
            }
        }
    }
}

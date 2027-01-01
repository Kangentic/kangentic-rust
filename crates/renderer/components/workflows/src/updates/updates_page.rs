//! The Updates page: the version that runs or waits, what is new in it, and the releases before it.

use std::rc::Rc;

use crate::updates::baked_release_notes::baked_release_notes;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{ConfigPatch, UpdateBlockedInfo, UpdatePhase, UpdateStatus};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::layout::app_chrome::{BESIDE_RAIL_CLASS, PAGE_HEADER_CLASS};
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_hooks::update_notices::new_since_version;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{COPY, EXTERNAL_LINK, LOCK, TRIANGLE_ALERT};
use kangentic_ui_settings_panel::settings::shared::ToggleSwitch;
use kangentic_ui_stores::updater::ReleaseHistory;
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_task_detail::app::{BrowserPage, TaskDetailPage};
use serde_json::{Map, Value};

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::updates::earlier_releases::{EarlierReleases, FullNotesLink, open_release_link};
use crate::updates::release_notes_sections::parse_release_sections;
use crate::updates::release_sections::ReleaseSections;
use crate::updates::update_state::{UpdateStateIcon, update_needs_attention};
use crate::workflow_text::count;

const PRIMARY_BUTTON_CLASS: &str = "flex flex-shrink-0 items-center gap-2 rounded-md bg-accent-emphasis px-4 py-2 text-sm font-medium text-accent-on transition-colors hover:bg-accent";
const SECONDARY_BUTTON_CLASS: &str = "flex flex-shrink-0 items-center gap-2 rounded-md border border-edge-input px-4 py-2 text-sm text-fg-secondary transition-colors hover:border-fg-faint disabled:opacity-50";

/// Whether the page is about the version that is on its way, and not the one that runs.
fn shows_pending_version(phase: UpdatePhase) -> bool {
    phase == UpdatePhase::Downloading || update_needs_attention(phase)
}

#[component]
fn StatusPill(status: Shared<UpdateStatus>, landing: bool) -> Element {
    let phase = status.phase;
    let just_updated = landing && matches!(phase, UpdatePhase::Idle | UpdatePhase::Checking);
    let has_accent = update_needs_attention(phase) && phase != UpdatePhase::Blocked;
    let label = match phase {
        _ if just_updated => t!("Updated", context: "updates page status pill"),
        UpdatePhase::Idle if status.supported => t!("Not checked yet"),
        UpdatePhase::Idle => t!("Updates off in this build"),
        UpdatePhase::Checking => t!("Checking"),
        UpdatePhase::Downloading => t!("Downloading"),
        UpdatePhase::Ready => t!("Update ready"),
        UpdatePhase::Waiting => t!("Waiting for agents"),
        UpdatePhase::UpToDate => t!("Up to date"),
        UpdatePhase::Blocked => t!("Can't install"),
    };
    let tone = if has_accent {
        "bg-accent/15 text-accent-fg"
    } else {
        "bg-surface-hover text-fg-muted"
    };
    let shown_phase = if just_updated {
        UpdatePhase::UpToDate
    } else {
        phase
    };
    rsx! {
        span {
            class: "inline-flex h-6 items-center gap-1.5 rounded-full px-2.5 text-xs font-semibold {tone}",
            "data-testid": "updates-status-pill",
            "data-phase": phase.as_str(),
            IconSlot { size: 14.0,
                UpdateStateIcon { phase: shown_phase, size: 14.0 }
            }
            {label}
        }
    }
}

/// The button of every phase. It is one element in the original too, so the focus on it stays when the phase
/// changes.
fn header_button(
    class: &'static str,
    test_id: &'static str,
    label: String,
    disabled: bool,
    has_lock: bool,
    tip: Vec<Attribute>,
    onclick: impl FnMut(MouseEvent) + 'static,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            onclick,
            disabled,
            class,
            "data-testid": test_id,
            ..tip,
            if has_lock {
                Icon { icon: LOCK, size: 14.0, "aria-hidden": "true" }
            }
            {label}
        }
    }
}

#[component]
fn HeaderAction(status: Shared<UpdateStatus>) -> Element {
    let updater = use_workflows_app().updater.clone();
    let checking = use_store(updater.store(), |state| state.checking);
    match status.phase {
        UpdatePhase::Ready => {
            let needs_password = status.password_required;
            let button = move |tip: Vec<Attribute>| {
                let updater = updater.clone();
                let label = t!("Restart to update");
                let restart = move |_| drop(updater.restart_to_update());
                header_button(
                    PRIMARY_BUTTON_CLASS,
                    "updates-restart",
                    label,
                    false,
                    needs_password,
                    tip,
                    restart,
                )
            };
            if needs_password {
                rsx! {
                    Tooltip { label: t!("Asks for your password"), draw: button }
                }
            } else {
                button(Vec::new())
            }
        }
        UpdatePhase::Waiting => {
            let cancel = move |_| updater.cancel_restart();
            header_button(
                SECONDARY_BUTTON_CLASS,
                "updates-cancel-restart",
                t!("Cancel"),
                false,
                false,
                Vec::new(),
                cancel,
            )
        }
        UpdatePhase::Blocked | UpdatePhase::Downloading => VNode::empty(),
        _ if !status.supported => VNode::empty(),
        phase => {
            let checking = checking || phase == UpdatePhase::Checking;
            let label = if checking {
                t!("Checking")
            } else {
                t!("Check for updates")
            };
            let check = move |_| drop(updater.check_now());
            header_button(
                SECONDARY_BUTTON_CLASS,
                "updates-check",
                label,
                checking,
                false,
                Vec::new(),
                check,
            )
        }
    }
}

fn copy_install_command(app: &WorkflowsApp, command: &str) {
    let copying = BrowserPage.copy_text(command);
    let window = app.board.window.clone();
    drop(app.board.start(async move {
        if let Err(error) = copying.await {
            window.report_failure("updater", "copy_install_command", &error);
        }
    }));
}

#[component]
fn BlockedNotice(blocked: UpdateBlockedInfo) -> Element {
    let app = use_workflows_app();
    let install_command = blocked
        .install_command
        .filter(|command| !command.is_empty());
    let download_url = blocked.download_url.filter(|url| !url.is_empty());
    rsx! {
        div {
            class: "mx-8 mb-6 flex flex-col gap-2.5 rounded-lg border border-edge bg-surface px-4 py-3.5",
            "data-testid": "updates-blocked",
            div { class: "flex items-center gap-2 text-sm text-fg-secondary",
                Icon {
                    icon: TRIANGLE_ALERT,
                    size: 15.0,
                    class: "flex-shrink-0 text-fg-muted",
                    "aria-hidden": "true",
                }
                span { "data-testid": "updates-blocked-message", "{blocked.message}" }
            }
            if let Some(command) = install_command {
                div { class: "text-sm text-fg-muted", {t!("Install it from a terminal:")} }
                div { class: "flex items-center gap-2.5 rounded-md bg-surface-hover py-2 pl-3 pr-2",
                    code {
                        class: "min-w-0 flex-1 select-text break-all font-mono text-[13px] text-fg",
                        "data-testid": "updates-install-command",
                        "{command}"
                    }
                    button {
                        r#type: "button",
                        onclick: {
                            let app = app.clone();
                            move |_| copy_install_command(&app, &command)
                        },
                        class: "flex flex-shrink-0 items-center gap-1.5 rounded-md border border-edge-input px-2.5 py-1 text-[13px] text-fg-secondary transition-colors hover:border-fg-faint",
                        "data-testid": "updates-copy-command",
                        Icon { icon: COPY, size: 13.0, "aria-hidden": "true" }
                        {t!("Copy")}
                    }
                }
            }
            if let Some(url) = download_url {
                button {
                    r#type: "button",
                    onclick: move |_| open_release_link(&app, url.clone()),
                    class: "flex w-fit items-center gap-1.5 text-sm text-accent-fg hover:underline",
                    "data-testid": "updates-download-link",
                    {t!("Download from GitHub")}
                    Icon { icon: EXTERNAL_LINK, size: 12.0, "aria-hidden": "true" }
                }
            }
        }
    }
}

/// The line under the version. Empty when nothing is known of its release.
fn header_meta(
    app: &WorkflowsApp,
    status: &UpdateStatus,
    release_date: Option<&str>,
) -> Option<String> {
    if status.phase == UpdatePhase::Waiting {
        let agent_count = status.waiting_agent_count.map_or(0, count);
        return Some(t!(
            "{count, plural, one {# agent is still working. Kangentic restarts when it finishes.} other {# agents are still working. Kangentic restarts when they finish.}}",
            count = agent_count
        ));
    }
    let release_date = release_date.filter(|date| !date.is_empty())?;
    let date = app.board.others.local_time().format_month_day(release_date);
    Some(t!("Released {date}", date = date))
}

/// What the page is about.
struct ShownRelease {
    version: String,
    notes: String,
    date: Option<String>,
}

fn shown_release(
    status: &UpdateStatus,
    history: &ReleaseHistory,
    app_version: &str,
) -> ShownRelease {
    let pending = status
        .version
        .as_deref()
        .filter(|_| shows_pending_version(status.phase));
    let version = pending.unwrap_or(app_version);
    let listed = match history {
        ReleaseHistory::Ok { releases } => {
            releases.iter().find(|release| release.version == version)
        }
        _ => None,
    };
    let listed_notes = listed.map(|release| release.body.as_str());
    let listed_date = listed.map(|release| release.published_at.as_str());
    let (notes, date) = if pending.is_some() {
        let own_notes = status
            .release_notes
            .as_deref()
            .filter(|notes| !notes.is_empty());
        (
            own_notes.or(listed_notes).unwrap_or_default(),
            status.release_date.as_deref().or(listed_date),
        )
    } else {
        (
            listed_notes.unwrap_or_else(|| baked_release_notes()),
            listed_date,
        )
    };
    ShownRelease {
        version: version.to_owned(),
        notes: notes.to_owned(),
        date: date.map(str::to_owned),
    }
}

fn save_auto_update(app: &WorkflowsApp, is_on: bool) {
    let patch = Map::from_iter([("autoUpdate".to_owned(), Value::Bool(is_on))]);
    let saving = app.board.configs.update_config(ConfigPatch(patch));
    let window = app.board.window.clone();
    drop(app.board.start(async move {
        if let Err(error) = saving.await {
            window.report_failure("config", "auto_update", &error);
        }
    }));
}

#[component]
pub fn UpdatesPage() -> Element {
    let app = use_workflows_app();
    let updater = app.updater.store();
    let status = use_store(updater, |state| state.status.clone());
    let history = use_store(updater, |state| state.history.clone());
    let expanded_versions = use_store(updater, |state| state.expanded_versions.clone());
    let landing = use_store(updater, |state| state.landing);
    let previous_version = use_store(updater, |state| state.previous_version.clone());
    let configs = app.board.configs.store();
    let app_version = use_store(configs, |state| state.app_version.clone()).unwrap_or_default();
    let auto_update = use_store(configs, |state| state.config.auto_update);
    let status_bar_visible = use_store(configs, |state| state.config.status_bar_visible);

    use_effect_on((), {
        let app = app.clone();
        move |()| {
            let document = page::document()?;
            Some(Listener::bubble(&document, "keydown", move |event| {
                if page::is_key(&event, "Escape") && !app.board.configs.get().settings_open {
                    app.updater.set(|state| state.close_page());
                }
            }))
        }
    });
    use_effect_on(history == ReleaseHistory::Idle, {
        let updater = app.updater.clone();
        move |is_idle| {
            if *is_idle {
                drop(updater.load_history());
            }
        }
    });

    let ShownRelease {
        version,
        notes,
        date,
    } = shown_release(&status, &history, &app_version);
    let sections = use_memo_with(notes, |notes| Rc::new(parse_release_sections(notes)));
    let meta = header_meta(&app, &status, date.as_deref());
    let blocked = status
        .blocked
        .clone()
        .filter(|_| status.phase == UpdatePhase::Blocked);
    let bottom = if status_bar_visible {
        "bottom-9"
    } else {
        "bottom-0"
    };
    let ontoggle = use_callback({
        let updater = app.updater.clone();
        move |version: String| {
            updater.set(|state| state.toggle_expanded(&version));
        }
    });
    rsx! {
        div {
            class: "fixed {BESIDE_RAIL_CLASS} right-0 top-10 {bottom} z-[42]",
            "data-testid": "updates-page",
            div { class: "flex h-full flex-col bg-surface",
                div {
                    class: "flex flex-shrink-0 items-center gap-1.5 border-b border-edge {PAGE_HEADER_CLASS}",
                    "data-testid": "updates-header",
                    IconSlot { size: 18.0, class: "flex-shrink-0 text-fg-muted",
                        UpdateStateIcon { phase: status.phase, size: 18.0 }
                    }
                    h1 { class: "min-w-0 flex-1 text-sm font-semibold text-fg", {t!("Updates")} }
                    label { class: "flex items-center gap-2.5 text-sm text-fg-muted",
                        {t!("Automatic updates", context: "updates page header switch")}
                        ToggleSwitch {
                            checked: auto_update,
                            onchange: {
                                let app = app.clone();
                                move |is_on| save_auto_update(&app, is_on)
                            },
                            aria_label: t!("Automatic updates", context: "updates page header switch"),
                            test_id: "updates-auto-update-switch",
                        }
                    }
                }
                div {
                    class: "min-h-0 flex-1 overflow-y-auto",
                    "data-testid": "updates-scroll",
                    div { class: "mx-auto w-full max-w-[984px] px-8 pb-10 pt-6",
                        article {
                            class: "overflow-hidden rounded-xl border border-edge bg-surface-raised",
                            "data-testid": "updates-hero",
                            div { class: "flex items-center gap-6 px-8 pb-6 pt-7",
                                div { class: "min-w-0 flex-1",
                                    StatusPill { status: status.clone(), landing }
                                    h2 {
                                        class: "mt-3 text-[28px] font-semibold leading-tight tracking-tight text-fg",
                                        "data-testid": "updates-version",
                                        // The name of the app and a number, which no language changes.
                                        if version.is_empty() {
                                            "Kangentic"
                                        } else {
                                            "Kangentic {version}"
                                        }
                                    }
                                    p {
                                        class: "mt-1.5 text-sm text-fg-muted",
                                        "data-testid": "updates-meta",
                                        {meta}
                                    }
                                }
                                HeaderAction { status: status.clone() }
                            }
                            if let Some(blocked) = blocked {
                                BlockedNotice { blocked }
                            }
                            div { class: "border-t border-edge px-8 py-6", ReleaseSections { sections } }
                            if !version.is_empty() {
                                div { class: "flex justify-end border-t border-edge px-8 py-3.5",
                                    FullNotesLink { version: version.clone() }
                                }
                            }
                        }
                        EarlierReleases {
                            history,
                            shown_version: version,
                            new_since: new_since_version(previous_version.as_deref(), &app_version),
                            expanded_versions,
                            ontoggle,
                        }
                    }
                }
            }
        }
    }
}

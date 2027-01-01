//! What shows before there is a project: `WelcomeScreen.tsx`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Piece, pieces, t};
use kangentic_shared_domain::git::MINIMUM_GIT_VERSION_DISPLAY;
use kangentic_shared_types::{DOCS_GETTING_STARTED_URL, DOCS_MOBILE_PAIRING_URL};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::projects::use_add_project::use_add_project;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{
    CHEVRON_DOWN, CIRCLE_CHECK_BIG, CIRCLE_EXCLAMATION_POINT, COPY, EXTERNAL_LINK, FILE_TEXT,
    FOLDER_OPEN, GIT_BRANCH, LOADER_CIRCLE, REFRESH_CW, TERMINAL,
};
use kangentic_ui_kit::{Icon, IconData, use_core};
use kangentic_ui_utils_board::format::agent_display_name::{
    RECOMMENDED_AGENT_ORDER, agent_install_url, agent_login_command,
};

use super::welcome_readiness::{WelcomeBlockedReason, WelcomeReadiness, derive_welcome_readiness};
use crate::app::use_layout_app;
use crate::page;

/// How many of the agents that are not here show at first.
const CURATED_NOT_FOUND_LIMIT: usize = 3;
const COPIED_MS: i32 = 2000;
/// A look for the programs shows for at least this long.
const LEAST_REFRESH_MS: i32 = 800;
const GIT_DOWNLOADS: &str = "https://git-scm.com/downloads";

/// A text, and what can be done about it. The dash between them goes when they do not fit on one line.
#[component]
fn StatusWithLink(status: String, children: Option<Element>) -> Element {
    rsx! {
        div { class: "min-w-0 -ml-1 pl-1 overflow-x-clip",
            div { class: "flex flex-wrap items-center -ml-[11px] text-xs",
                span { class: "pl-[11px] text-fg-faint", {status} }
                if let Some(children) = children {
                    span { class: "relative pl-[11px] text-fg-faint",
                        span { class: "absolute left-1", "aria-hidden": "true", "-" }
                        {children}
                    }
                }
            }
        }
    }
}

/// A program this computer may have.
#[component]
fn DetectionRow(
    name: String,
    test_id: String,
    found: bool,
    version: Option<String>,
    install_url: Option<&'static str>,
    loading: bool,
    /// `false` for one that is known to be signed out.
    #[props(default = true)]
    signed_in: bool,
    login_command: Option<&'static str>,
    /// Whether the sign-in is the next step, and not a side remark.
    #[props(default)]
    sign_in_is_action: bool,
    #[props(default)] class: &'static str,
) -> Element {
    let core = use_core();
    let mut copied = use_signal(|| false);
    let feedback = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
    let signed_out = !loading && found && !signed_in;
    let sign_in_row = signed_out && sign_in_is_action;
    let ready = !loading && found && !signed_out;
    let copy = use_callback(move |command: &'static str| {
        // As in the original, it says so before it is known. The call writes, so nobody has to wait for it.
        drop(page::copy_text(command));
        copied.set(true);
        feedback.replace(Timeout::new(COPIED_MS, move || copied.set(false)));
    });
    let copy_label = login_command.map(|command| {
        t!(
            "Copy \"{loginCommand}\" to clipboard",
            loginCommand = command
        )
    });
    let copy_test_id = format!("{test_id}-copy-login");
    let version = version.filter(|version| !version.is_empty());
    let name_class = if ready || sign_in_row {
        "text-fg"
    } else {
        "text-fg-muted"
    };
    rsx! {
        div { class: "border border-edge rounded-lg p-3{class}", "data-testid": test_id,
            div { class: "flex items-start gap-2",
                div { class: "w-4 h-5 flex items-center justify-center shrink-0",
                    if loading {
                        Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin text-fg-faint" }
                    } else if sign_in_row {
                        Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 14.0, class: "text-attention" }
                    } else if ready {
                        Icon { icon: CIRCLE_CHECK_BIG, size: 14.0, class: "text-fg" }
                    } else {
                        div { class: "w-3.5 h-3.5 rounded-full border border-fg-faint/30" }
                    }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "text-sm font-medium leading-5 {name_class}", {name} }
                    div { class: "min-h-4 flex items-center min-w-0",
                        if loading {
                            span { class: "text-xs text-fg-faint", {t!("Checking...")} }
                        } else if sign_in_row {
                            span { class: "text-xs text-fg-muted", {t!("Not signed in")} }
                        } else if signed_out {
                            StatusWithLink {
                                status: t!("Not signed in"),
                                children: login_command.map(|command| rsx! {
                                    Tooltip {
                                        label: if copied() { "" } else { command },
                                        draw: {
                                            let (label, test_id) = (copy_label.clone(), copy_test_id.clone());
                                            move |tip: Vec<Attribute>| rsx! {
                                                button {
                                                    r#type: "button",
                                                    onclick: move |_| copy(command),
                                                    "aria-label": label.clone(),
                                                    "data-testid": test_id.clone(),
                                                    class: "inline-flex items-center gap-0.5 text-xs text-fg-muted underline underline-offset-2 decoration-fg-faint hover:text-fg cursor-pointer transition-colors",
                                                    ..tip,
                                                    if copied() {
                                                        {t!("Copied!")}
                                                    } else {
                                                        {t!("Copy login")}
                                                    }
                                                }
                                            }
                                        },
                                    }
                                }),
                            }
                        } else if found {
                            span { class: "text-xs text-fg-muted",
                                if let Some(version) = version {
                                    {t!("v{version}", version = version)}
                                } else {
                                    {t!("Installed")}
                                }
                            }
                        } else {
                            StatusWithLink {
                                status: t!("Not installed"),
                                children: install_url.map(|url| rsx! {
                                    button {
                                        r#type: "button",
                                        class: "inline-flex items-center gap-0.5 text-xs text-fg-muted underline underline-offset-2 decoration-fg-faint hover:text-fg cursor-pointer transition-colors",
                                        onclick: move |_| open_external(&core, url.to_owned()),
                                        {t!("Install")}
                                        Icon { icon: EXTERNAL_LINK, size: 10.0 }
                                    }
                                }),
                            }
                        }
                    }
                }
                if let Some(command) = login_command.filter(|_| sign_in_row) {
                    button {
                        r#type: "button",
                        onclick: move |_| copy(command),
                        "aria-label": copy_label.clone(),
                        "data-testid": copy_test_id.clone(),
                        class: "self-center shrink-0 inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md border border-edge bg-surface-raised text-xs text-fg-muted hover:bg-surface-hover hover:text-fg cursor-pointer transition-colors",
                        if copied() {
                            {t!("Copied!")}
                        } else {
                            Icon { icon: COPY, size: 12.0 }
                            for piece in pieces(&t!("Copy <0>{loginCommand}</0>", loginCommand = command)) {
                                match piece {
                                    Piece::Text(text) => rsx! { {text} },
                                    Piece::Element { inside, .. } => rsx! {
                                        code { class: "font-mono text-fg", {plain_text(&inside)} }
                                    },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DetectionRowSkeleton() -> Element {
    rsx! {
        div { class: "border border-edge rounded-lg p-3 animate-pulse",
            div { class: "flex items-start gap-2",
                div { class: "w-4 h-5 flex items-center justify-center shrink-0",
                    div { class: "w-3.5 h-3.5 rounded-full bg-fg-faint/20" }
                }
                div { class: "min-w-0",
                    div { class: "h-5 flex items-center",
                        div { class: "h-4 w-20 bg-fg-faint/20 rounded" }
                    }
                    div { class: "h-4 flex items-center",
                        div { class: "h-3 w-16 bg-fg-faint/20 rounded" }
                    }
                }
            }
        }
    }
}

/// The agent to sign in to has a row for itself.
const fn row_class(is_next_step: bool) -> &'static str {
    if is_next_step { " col-span-full" } else { "" }
}

fn plain_text(pieces: &[Piece]) -> String {
    let texts = pieces.iter().map(|piece| match piece {
        Piece::Text(text) => text.clone(),
        Piece::Element { inside, .. } => plain_text(inside),
    });
    texts.collect()
}

/// What is missing, or `None` when nothing is.
fn blocked_message(readiness: &WelcomeReadiness) -> Option<String> {
    Some(match readiness.blocked_reason? {
        WelcomeBlockedReason::Detecting => t!("Checking your setup"),
        WelcomeBlockedReason::NoGitNoAgent => t!("Install git and one agent CLI to run tasks."),
        WelcomeBlockedReason::NoGit => t!("Install git to run tasks."),
        WelcomeBlockedReason::NoAgent => t!("Install one agent CLI to run tasks."),
        WelcomeBlockedReason::SignIn => {
            let agent = readiness.sign_in_agent.as_ref();
            let name = agent.map_or("", |agent| agent.display_name.as_str());
            t!(
                "Sign in to {signedOutAgentName} to run tasks.",
                signedOutAgentName = name
            )
        }
    })
}

/// The one line for a computer that has all it takes: which git and which agents.
#[component]
fn FoundLine(git_fact: String, agent_fact: String) -> Element {
    let sentence = t!(
        "<0>Found</0><1>{gitFact}</1><2>and</2><3><4>{agentFact}</4></3>",
        gitFact = git_fact,
        agentFact = agent_fact
    );
    rsx! {
        span { class: "flex items-center gap-1.5 min-w-0",
            for piece in pieces(&sentence) {
                match piece {
                    Piece::Text(text) => rsx! { {text} },
                    Piece::Element { name, inside } => {
                        let text = plain_text(&inside);
                        match name.as_str() {
                            "1" => rsx! {
                                span { class: "shrink-0 text-fg font-medium", {text} }
                            },
                            "3" => rsx! {
                                span { class: "flex min-w-0 text-fg font-medium",
                                    span { class: "truncate", {text} }
                                }
                            },
                            _ => rsx! {
                                span { class: "shrink-0 text-fg-muted", {text} }
                            },
                        }
                    }
                }
            }
        }
    }
}

/// What a project gets, one of three.
#[component]
fn Promise(icon: IconData, title: String, text: String) -> Element {
    rsx! {
        div { class: "flex items-start gap-3",
            div { class: "mt-0.5 text-fg-muted",
                Icon { icon, size: 18.0 }
            }
            div {
                div { class: "text-fg text-sm font-medium", {title} }
                div { class: "text-fg-faint text-sm", {text} }
            }
        }
    }
}

/// A link to the documentation.
#[component]
fn DocsLink(url: &'static str, label: String, test_id: &'static str) -> Element {
    let core = use_core();
    rsx! {
        Tooltip {
            label: url,
            draw: move |tip: Vec<Attribute>| {
                let core = core.clone();
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| open_external(&core, url.to_owned()),
                        class: "inline-flex items-center gap-1 text-fg-muted underline underline-offset-2 decoration-fg-faint hover:text-fg cursor-pointer transition-colors",
                        "data-testid": test_id,
                        ..tip,
                        {label.clone()}
                        Icon { icon: EXTERNAL_LINK, size: 12.0 }
                    }
                }
            },
        }
    }
}

/// The programs a task needs, and which of them are here.
#[component]
fn SetupPanel(
    refreshing: ReadSignal<bool>,
    onrefresh: Callback<()>,
    show_all: Signal<bool>,
) -> Element {
    let app = use_layout_app();
    let agents = use_store(app.configs.store(), |config| config.agent_list.clone());
    let is_loaded = use_store(app.configs.store(), |config| config.agent_list_loaded);
    let git = use_store(app.configs.store(), |config| config.git_info.clone());
    let mut show_all = show_all;
    let readiness = derive_welcome_readiness(git.as_ref().map(|git| git.found), &agents, is_loaded);
    let mut not_found: Vec<_> = agents
        .iter()
        .filter(|agent| !agent.found)
        .cloned()
        .collect();
    not_found.sort_by_key(|agent| {
        let place = RECOMMENDED_AGENT_ORDER
            .iter()
            .position(|name| *name == agent.name);
        place.unwrap_or(RECOMMENDED_AGENT_ORDER.len())
    });
    let not_found_count = not_found.len();
    if !show_all() {
        not_found.truncate(CURATED_NOT_FOUND_LIMIT);
    }
    let hidden_count = not_found_count - not_found.len();
    let is_action = readiness.sign_in_is_action;
    rsx! {
        div {
            id: "welcome-setup-panel",
            class: "px-3 pt-3 pb-3 border-t border-edge space-y-3",
            div { class: "flex items-center justify-between",
                div { class: "text-xs text-fg-faint uppercase tracking-wider", {t!("Core")} }
                Tooltip {
                    label: t!("Check again for git and agent CLIs"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            onclick: move |_| onrefresh(()),
                            disabled: refreshing(),
                            class: "inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs text-fg-muted bg-surface-raised hover:bg-surface-hover hover:text-fg cursor-pointer transition-colors disabled:opacity-50 disabled:cursor-not-allowed",
                            "data-testid": "welcome-refresh",
                            ..tip,
                            Icon { icon: REFRESH_CW, size: 12.0 }
                            {t!("Refresh")}
                        }
                    },
                }
            }
            div { class: "grid grid-cols-3 gap-2 text-left",
                if let Some(git) = &git {
                    DetectionRow {
                        name: "Git",
                        test_id: "welcome-git-status",
                        found: git.found,
                        version: git.version.clone(),
                        install_url: GIT_DOWNLOADS,
                        loading: refreshing(),
                    }
                } else {
                    DetectionRowSkeleton {}
                }
            }
            if let Some(git) = git.as_ref().filter(|git| git.found && !git.meets_minimum) {
                p { class: "flex items-center gap-2 text-xs text-fg-muted text-left",
                    Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 14.0, class: "text-attention shrink-0" }
                    span {
                        {
                            t!(
                                "Git {gitVersion} is older than the recommended {minimumGitVersion} - worktrees may not work.",
                                gitVersion = git.version.clone().unwrap_or_default(), minimumGitVersion =
                                MINIMUM_GIT_VERSION_DISPLAY
                            )
                        }
                    }
                }
            }
            div { class: "text-xs text-fg-faint uppercase tracking-wider pt-1", {t!("Agents")} }
            div {
                class: "grid grid-cols-3 gap-2 text-left",
                "data-testid": "welcome-agent-grid",
                if is_loaded {
                    for agent in readiness.ordered_found_agents {
                        DetectionRow {
                            key: "{agent.name}",
                            name: agent.display_name.clone(),
                            test_id: "welcome-agent-{agent.name}",
                            found: true,
                            version: agent.version.clone(),
                            install_url: agent_install_url(Some(&agent.name)),
                            loading: refreshing(),
                            signed_in: agent.authenticated != Some(Some(false)),
                            login_command: agent_login_command(Some(&agent.name)),
                            sign_in_is_action: is_action,
                            class: row_class(is_action && agent.authenticated == Some(Some(false))),
                        }
                    }
                    for agent in not_found {
                        DetectionRow {
                            key: "{agent.name}",
                            name: agent.display_name.clone(),
                            test_id: "welcome-agent-{agent.name}",
                            found: false,
                            version: agent.version.clone(),
                            install_url: agent_install_url(Some(&agent.name)),
                            loading: refreshing(),
                        }
                    }
                } else {
                    DetectionRowSkeleton {}
                    DetectionRowSkeleton {}
                    DetectionRowSkeleton {}
                }
            }
            if is_loaded && hidden_count > 0 {
                button {
                    r#type: "button",
                    onclick: move |_| show_all.set(true),
                    class: "text-xs text-fg-muted underline underline-offset-2 decoration-fg-faint hover:text-fg cursor-pointer transition-colors",
                    {
                        t!(
                            "{agentCount, plural, one {Show all # agent} other {Show all # agents}}", agentCount
                            = agents.len()
                        )
                    }
                }
            }
        }
    }
}

#[component]
pub fn WelcomeScreen() -> Element {
    let app = use_layout_app();
    let add_project = use_add_project();
    let app_version = use_store(app.configs.store(), |config| config.app_version.clone());
    let agents = use_store(app.configs.store(), |config| config.agent_list.clone());
    let is_loaded = use_store(app.configs.store(), |config| config.agent_list_loaded);
    let git = use_store(app.configs.store(), |config| config.git_info.clone());
    let refreshing = use_signal(|| false);
    let show_all = use_signal(|| false);
    // Here and not in the panel, which can close before the answers come.
    let refresh = use_callback({
        let configs = app.configs.clone();
        move |()| {
            let mut refreshing = refreshing;
            refreshing.set(true);
            let git = configs.detect_git(Some(true));
            let agents = configs.load_agent_list(Some(true));
            let least = page::wait(LEAST_REFRESH_MS);
            spawn(async move {
                least.await;
                // As in the original, a look that failed leaves the rows waiting.
                if git.await.is_ok() && agents.await.is_ok() {
                    refreshing.set(false);
                }
            });
        }
    });
    let mut chosen_expanded = use_signal(|| None::<bool>);

    let readiness = derive_welcome_readiness(git.as_ref().map(|git| git.found), &agents, is_loaded);
    let is_resolved = readiness.detection_resolved;
    let is_blocked = is_resolved && !readiness.ready_to_run;
    let is_expanded = chosen_expanded().unwrap_or(is_blocked);
    let message = blocked_message(&readiness);
    let known = |version: &Option<String>| version.clone().filter(|version| !version.is_empty());
    let git_version = git.as_ref().and_then(|git| known(&git.version));
    let git_fact = git_version.map_or_else(|| "Git".to_owned(), |version| format!("Git {version}"));
    let agent_fact = if let [agent] = readiness.ready_agents.as_slice() {
        match known(&agent.version) {
            Some(version) => format!("{} {version}", agent.display_name),
            None => agent.display_name.clone(),
        }
    } else {
        t!(
            "{foundAgentCount, plural, one {# agent} other {# agents}}",
            foundAgentCount = readiness.ready_agents.len()
        )
    };
    let open_class = if is_resolved {
        "bg-accent text-accent-on hover:opacity-90 cursor-pointer"
    } else {
        "bg-accent/40 text-accent-on/60 cursor-not-allowed"
    };
    let toggle_class = if is_resolved {
        "cursor-pointer group hover:bg-surface-hover/50"
    } else {
        "cursor-default"
    };
    rsx! {
        div { class: "flex-1 flex justify-center items-start pt-[10vh] text-fg-faint overflow-y-auto",
            div { class: "text-center w-full max-w-2xl px-4",
                {app.elsewhere.overseer_mascot(7.0, "wave-once", "blink-loop", "mx-auto mb-6")}
                div { class: "flex items-center justify-center gap-2.5 mb-1",
                    h1 { class: "text-4xl font-bold text-fg leading-none", "Kangentic" }
                    if let Some(app_version) = known(&app_version) {
                        span {
                            class: "self-center translate-y-[3px] text-xs font-medium text-fg-muted",
                            "data-testid": "welcome-app-version",
                            {t!("v{appVersion}", appVersion = app_version)}
                        }
                    }
                }
                p { class: "text-lg text-fg-muted mb-0", {t!("Kanban for AI coding agents")} }
                div { class: "mt-8 text-center",
                    button {
                        onclick: move |_| add_project.start_add_project(None),
                        disabled: !is_resolved,
                        class: "inline-flex items-center gap-2 px-8 py-3 rounded-lg font-medium shadow-md transition-opacity {open_class}",
                        "data-testid": "welcome-open-project",
                        if is_resolved {
                            Icon { icon: FOLDER_OPEN, size: 20.0 }
                            {t!("Open a project")}
                        } else {
                            Icon { icon: LOADER_CIRCLE, size: 20.0, class: "animate-spin" }
                            {t!("Checking your setup")}
                        }
                    }
                    if is_blocked {
                        p { class: "text-sm text-fg-faint mt-2",
                            {t!("You can look around now and install an agent later.")}
                        }
                    }
                }
                div { class: "mt-8 pt-8 border-t border-edge",
                    div { class: "w-full border border-edge rounded-lg text-left overflow-hidden",
                        button {
                            r#type: "button",
                            onclick: move |_| chosen_expanded.set(Some(!is_expanded)),
                            disabled: !is_resolved,
                            class: "w-full flex items-center justify-between gap-4 px-3 py-2.5 text-left transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent {toggle_class}",
                            "data-testid": "welcome-setup-toggle",
                            "aria-expanded": is_expanded.to_string(),
                            "aria-controls": "welcome-setup-panel",
                            span {
                                role: "status",
                                "aria-live": "polite",
                                class: "flex items-center gap-2 text-sm text-fg min-w-0",
                                "data-testid": "welcome-readiness",
                                if !is_resolved {
                                    Icon { icon: LOADER_CIRCLE, size: 14.0, class: "animate-spin text-fg-faint shrink-0" }
                                } else if is_blocked {
                                    Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 14.0, class: "text-attention shrink-0" }
                                } else {
                                    Icon { icon: CIRCLE_CHECK_BIG, size: 14.0, class: "text-fg shrink-0" }
                                }
                                if let Some(message) = message {
                                    span { class: "truncate", {message} }
                                } else {
                                    FoundLine { git_fact, agent_fact }
                                }
                            }
                            if is_resolved {
                                span { class: "inline-flex items-center gap-1 text-xs text-fg-muted group-hover:text-fg transition-colors shrink-0",
                                    if is_expanded {
                                        {t!("Hide setup")}
                                    } else {
                                        {t!("Show setup")}
                                    }
                                    Icon {
                                        icon: CHEVRON_DOWN,
                                        size: 12.0,
                                        class: if is_expanded { "transition-transform rotate-180" } else { "transition-transform" },
                                    }
                                }
                            }
                        }
                        if is_expanded {
                            SetupPanel { refreshing, onrefresh: refresh, show_all }
                        }
                    }
                }
                div { class: "mt-8 border-t border-edge pt-5 text-left",
                    div { class: "text-xs text-fg-faint uppercase tracking-wider mb-3",
                        {t!("When you open a project")}
                    }
                    div { class: "space-y-4",
                        Promise {
                            icon: FILE_TEXT,
                            title: t!("Reads your project's setup"),
                            text: t!("Agents run inside your repo, so they pick up the instructions and config already there"),
                        }
                        Promise {
                            icon: GIT_BRANCH,
                            title: t!("Isolates every task"),
                            text: t!("Each task runs on its own branch, so two agents never edit the same files"),
                        }
                        Promise {
                            icon: TERMINAL,
                            title: t!("Runs real terminals"),
                            text: t!("Watch an agent work and type back to steer it"),
                        }
                    }
                }
                div { class: "mt-6 mb-8 flex items-center justify-center gap-4 text-sm",
                    DocsLink {
                        url: DOCS_GETTING_STARTED_URL,
                        label: t!("Read the setup guide"),
                        test_id: "welcome-setup-guide",
                    }
                    DocsLink {
                        url: DOCS_MOBILE_PAIRING_URL,
                        label: t!("Pair a phone"),
                        test_id: "welcome-pair-phone",
                    }
                }
            }
        }
    }
}

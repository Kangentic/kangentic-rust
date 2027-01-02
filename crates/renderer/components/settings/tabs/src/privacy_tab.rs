//! What is collected, and how to turn it off: `PrivacyTab.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_ui_common::asking::{Show as _, ask};
use kangentic_ui_common::fields::setting_text::SETTING_LABEL_CLASS;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_common::page::{self, Timeout};
use kangentic_ui_kit::icon::{CHART_COLUMN, CHECK, COPY, HARD_DRIVE, MAIL, TOGGLE_LEFT};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::settings::settings_card::{CardTile, SettingsCard};
use kangentic_window_api::messages::analytics::GetClientId;
use wasm_bindgen_futures::JsFuture;

use crate::fields::tile::{glyph, ids};
use crate::rich::with_parts;

const PRIVACY_CONTACT_EMAIL: &str = "support@kangentic.com";
const COPIED_MS: i32 = 1500;

const COLLECTED: &[Message] = &[
    msg!("App launches, operating system and version, architecture, and app language"),
    msg!("App crashes and errors (stack traces with machine-specific paths removed from app code)"),
    msg!(
        "For a handled error, its type, a fixed failure code and, for an interface crash, the names of the components it was in (never the error's own text)"
    ),
    msg!(
        "For a failed git step, fixed codes for which git command failed, its exit code, what git refused, the kind of text it wrote, the reason the system gave, the kind of git file found and whether a task folder was left (never git's own text or its path)"
    ),
    msg!(
        "For a task folder that could not be removed, whether the app had just stopped a process there and whether what held it was the app's own (never which program)"
    ),
    msg!(
        "For a deleted project's folder that could not be removed, a range for how long the app tried, whether a process was left running there and whether what held it was the app's own (never which program)"
    ),
    msg!(
        "When a cleanup of leftover task folders stops itself, how many folders and tasks it counted and a range for the newest folder's age (never their names)"
    ),
    msg!(
        "When the app's search file is missing, a range for how many of the app's packages are missing"
    ),
    msg!(
        "When the app holds many file handles, ranges for how many it held, of which kinds, and how long it had been running"
    ),
    msg!(
        "When a database write had to wait, a range for how long a background write held the database"
    ),
    msg!(
        "When the computer runs low on memory, ranges for how much the app, its agents and other programs were using"
    ),
    msg!(
        "For a failed automation, its trigger and, for a pasted message, fixed codes for what the paste saw and a size range for the output after it (never the output)"
    ),
    msg!(
        "For a pull request read whose output could not be read, a fixed code for its shape, a size range, what asked for it and a range for how long it ran (never the output)"
    ),
    msg!(
        "For an agent account whose sign-in could not be read, a fixed code for the shape of the answer and a size range (never the answer)"
    ),
    msg!(
        "When no agent account could run a start, how many accounts had each sign-in status (never which accounts)"
    ),
    msg!(
        "For an agent that failed to start, whether the computer was online and could look up names (never which network)"
    ),
    msg!(
        "For an agent that failed to start on an SSH host, whether a dropped connection lost the host's answer and whether the host had the request (never which host)"
    ),
    msg!(
        "For an agent that failed to start, where its hooks found Node.js, the file type of its command, and a fixed code for a program the shell could not start (never its name)"
    ),
    msg!(
        "For an agent that failed to start, fixed codes for a command its shell's own startup could not run and for what the shell showed last (never the text)"
    ),
    msg!("For an agent whose start failed or ran late, whether its CLI trusted Kangentic's hooks"),
    msg!(
        "For an agent whose start failed or ran late, whether Kangentic marked its folder trusted for its CLI (never which folder)"
    ),
    msg!(
        "For an agent that failed to start, fixed codes for its last status and screen, how its previous run ended, and what became of the retry (never the text)"
    ),
    msg!(
        "For a Designer that stalled at its start, whether its agent had started and where its screen mode was set (never the setting's value)"
    ),
    msg!("For a crash while the app was closing, whether you, an update or the system closed it"),
    msg!(
        "For dictation that did not finish in time, the engine and model type, a range for how long the hold lasted, and how the dictation process answered (never what was said)"
    ),
    msg!(
        "For a page screenshot that timed out, whether the page was still loading, whether it answered the app, and whether it loaded again meanwhile (never which page)"
    ),
    msg!(
        "With an error, the app's state as fixed ranges: time running, time since the computer woke, which window it came from, whether the window was showing or focused, how long since it was last focused, and whether the processor was slowed"
    ),
    msg!("With an error on a Mac, whether App Nap was held off and how hot the computer ran"),
    msg!(
        "A random id for each mobile relay connection attempt, which the relay's own log also keeps for about a week"
    ),
    msg!("Task and project creation counts"),
    msg!("Agent session starts, exit codes, and duration"),
    msg!("Which features get used, as daily counts (never their content)"),
    msg!("The domain of an artifact link we do not recognise, once (never the rest of the link)"),
    msg!(
        "When a Designer publish gets no link or a resume is turned down, the agent and a fixed reason (never the link or the conversation)"
    ),
    msg!(
        "When an artifact or its picture does not draw, or a copied claude.ai page is laid out in a new way, a fixed reason (never the artifact or its link)"
    ),
];

const NOT_COLLECTED: &[Message] = &[
    msg!("Task titles, descriptions, or any user-generated content"),
    msg!("File paths, project names, or code"),
    msg!("Usernames, emails, or account names"),
];

#[component]
fn TileHeading(children: Element) -> Element {
    rsx! {
        div { class: "{SETTING_LABEL_CLASS} mb-1.5", {children} }
    }
}

fn list(items: &'static [Message]) -> Element {
    rsx! {
        ul { class: "list-disc pl-4 text-sm text-fg-muted space-y-1",
            for item in items {
                li { {item.show()} }
            }
        }
    }
}

/// Nothing while there is no id, as when analytics are off or could not be read.
#[component]
fn AnalyticsIdTile() -> Element {
    let core = use_core();
    let mut client_id = use_signal(|| None::<String>);
    let mut copied = use_signal(|| false);
    let mut timer = use_hook(|| CopyValue::new(None::<Timeout>));
    use_hook(|| {
        spawn(async move {
            if let Ok(resolved) = ask(&core, GetClientId {}).await {
                client_id.set(resolved);
            }
        })
    });
    let show_copied = use_callback(move |()| {
        if !copied() {
            copied.set(true);
            timer.set(Timeout::new(COPIED_MS, move || copied.show(false)));
        }
    });
    let Some(client_id) = client_id().filter(|id| !id.is_empty()) else {
        return VNode::empty();
    };
    let copy = {
        let client_id = client_id.clone();
        move |_| {
            let Some(window) = page::window() else {
                return;
            };
            let written = window.navigator().clipboard().write_text(&client_id);
            spawn(async move {
                match JsFuture::from(written).await {
                    Ok(_) => show_copied.call(()),
                    Err(error) => tracing::warn!(?error, "[privacy] analytics ID copy failed"),
                }
            });
        }
    };
    rsx! {
        CardTile {
            TileHeading { {t!("Analytics ID")} }
            div { class: "flex items-center gap-2",
                code {
                    class: "font-mono text-xs text-fg-secondary select-text",
                    "data-testid": "privacy-analytics-id",
                    {client_id}
                }
                button {
                    r#type: "button",
                    "data-testid": "privacy-analytics-id-copy",
                    "aria-label": t!("Copy analytics ID"),
                    onclick: copy,
                    class: "inline-flex h-6 w-6 items-center justify-center rounded text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg cursor-pointer",
                    if copied() {
                        Icon { icon: CHECK, size: 14.0, class: "text-green-400" }
                    } else {
                        Icon { icon: COPY, size: 14.0 }
                    }
                }
            }
            p { class: "mt-1 text-xs text-fg-muted", {t!("Quote it to ask us to delete your data.")} }
        }
    }
}

#[component]
pub fn PrivacyTab() -> Element {
    let core = use_core();
    let variable = |name: String| {
        rsx! {
            code { class: "font-mono", {name} }
        }
    };
    let tab_name = |name: String| {
        rsx! {
            span { class: "text-fg-secondary", {name} }
        }
    };
    let address = move |address: String| {
        let core = core.clone();
        rsx! {
            button {
                r#type: "button",
                "data-testid": "privacy-contact-email",
                onclick: move |_| open_external(&core, format!("mailto:{PRIVACY_CONTACT_EMAIL}")),
                class: "text-fg-secondary underline underline-offset-2 hover:text-fg transition-colors cursor-pointer",
                {address}
            }
        }
    };
    rsx! {
        div { class: "space-y-4",
            SettingsCard {
                icon: glyph(CHART_COLUMN),
                label: t!("Analytics"),
                description: t!("Usage counts with an analytics ID, never your content."),
                search_ids: ids(["privacy.info"]),
                CardTile {
                    TileHeading { {t!("What we collect")} }
                    {list(COLLECTED)}
                }
                CardTile {
                    TileHeading { {t!("What we don't collect")} }
                    {list(NOT_COLLECTED)}
                }
                CardTile { class: "space-y-2",
                    TileHeading { {t!("How it works")} }
                    p { class: "text-sm text-fg-muted leading-relaxed",
                        {t!("Usage analytics go to Kangentic's own server, which runs Umami, an open-source analytics platform. No cookies. Your IP address gives a country and region, and is never stored. An analytics ID, not linked to your name, email or account, is sent with each event.")}
                    }
                    p { class: "text-sm text-fg-muted leading-relaxed",
                        {t!("Crash and error reports go to Sentry so bugs can be diagnosed and fixed. Stack traces are recorded with machine-specific paths removed from app code; no task content, code, or personal data is attached.")}
                    }
                }
                AnalyticsIdTile {}
            }
            SettingsCard {
                icon: glyph(HARD_DRIVE),
                label: t!("Knowledge Graph"),
                description: t!("What runs on this device, and what goes to the agent you choose."),
                search_ids: ids(["privacy.info"]),
                CardTile {
                    p { class: "text-sm text-fg-muted leading-relaxed",
                        {with_parts(&t!("Indexing and the local model that finds by meaning live in the <0>Knowledge Graph</0> tab, and run on your device with no API key. When you ask a question, the agent you choose there receives it with the board's task list, the conversation passages and code found for it, and the chat so far. To write a task summary, it receives that task's title, description, commits, changed files and closing messages."), tab_name)}
                    }
                }
            }
            SettingsCard {
                icon: glyph(TOGGLE_LEFT),
                label: t!("Opting out"),
                description: t!("Environment variables that turn telemetry off."),
                search_ids: ids(["privacy.info"]),
                CardTile {
                    p { class: "text-sm text-fg-muted leading-relaxed",
                        {with_parts(&t!("Set <0>KANGENTIC_TELEMETRY=0</0> as an environment variable to disable all telemetry (analytics and error reporting). Set <1>KANGENTIC_ERROR_REPORTING=0</1> to disable only error reporting while keeping usage analytics."), variable)}
                    }
                }
            }
            SettingsCard {
                icon: glyph(MAIL),
                label: t!("Questions"),
                description: t!("Ask us anything about what Kangentic collects."),
                search_ids: ids(["privacy.info"]),
                CardTile {
                    p { class: "text-sm text-fg-muted leading-relaxed",
                        {with_parts(&t!("Write to <0>{PRIVACY_CONTACT_EMAIL}</0>.", PRIVACY_CONTACT_EMAIL = PRIVACY_CONTACT_EMAIL), address)}
                    }
                }
            }
        }
    }
}

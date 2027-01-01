//! An account in the list of its agent: who it is, how it stands, what is left of its usage, and what can be
//! done with it.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::{account_frees_at, is_signed_out_status};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentAccount, AgentAccountKind, AgentAccountStatus, AgentUsageWindowShape, Number,
    RateLimitWindow,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::controls::kebab_menu::{KebabMenu, KebabMenuItem};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};
use kangentic_ui_kit::icon::{
    ARROW_LEFT_RIGHT, CHECK, ELLIPSIS_VERTICAL, GRIP_VERTICAL, KEY_ROUND, LOADER_CIRCLE, LOG_IN,
    ROTATE_CCW, TRASH_2, TRIANGLE_EXCLAMATION_POINT,
};
use kangentic_ui_utils_board::format::agent_display_name::agent_display_name;
use kangentic_ui_utils_text::rate_limit_window::{
    AccountUsageLine, account_usage_lines, live_rate_limit_windows, rate_limit_window_label,
    window_elapsed_percentage,
};

use super::account_row_layout::{
    ACCOUNT_ROW_TOP_LINE_CLASS, ACCOUNT_USAGE_GRID_CLASS, ACCOUNT_USAGE_PERCENT_CELL_CLASS,
    ACCOUNT_USAGE_RESET_CELL_CLASS,
};
use crate::app::use_stats_accounts_app;
use crate::settings::settings_card::CardTile;

/// A tint of the element's own text color.
fn tint(percent: u8) -> String {
    format!("color-mix(in srgb, currentColor {percent}%, transparent)")
}

const ACTIVE_CLASS: &str = "inline-flex h-6 w-[88px] flex-shrink-0 items-center justify-center gap-[5px] rounded-md border text-xs font-medium text-active";
const SWITCH_BUTTON_CLASS: &str = "inline-flex h-6 w-[88px] flex-shrink-0 items-center justify-center gap-[5px] rounded-md border text-xs border-edge-input text-fg hover:bg-surface-hover focus:outline-none focus-visible:ring-1 focus-visible:ring-accent";
/// The one that grows with its words.
const LIMIT_SLOT_CLASS: &str = "inline-flex h-6 min-w-[88px] flex-shrink-0 items-center justify-center gap-[5px] whitespace-nowrap rounded-md border px-2 text-xs text-fg-muted";
const TAG_CLASS: &str = "flex-shrink-0 whitespace-nowrap rounded border border-edge px-1.5 text-[11px] leading-4 text-fg-muted";

/// On the parts of a row that step back while the account takes no session.
const MUTED_CLASS: &str = "opacity-45";

#[derive(Props, Clone, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "each is a fact of its own")]
pub struct AccountRowProps {
    pub account: AgentAccount,
    /// New sessions start on it now.
    pub active: bool,
    /// The agent has more accounts than this one.
    pub reorderable: bool,
    /// The order is the user's, so the row has a grip.
    pub order_editable: bool,
    pub reports_usage: bool,
    /// The windows the agent always has. Each gets a line.
    pub usage_windows: Vec<AgentUsageWindowShape>,
    /// A switch also moves the sessions that run.
    pub switch_moves_sessions: bool,
    /// The agent's accounts are key files.
    pub key_file_agent: bool,
    /// The app can run the agent's own sign-in in the agent's own home.
    pub own_sign_in_available: bool,
    /// The agent's own login can leave the list. It stays signed in.
    pub own_removable: bool,
    /// Milliseconds since 1970.
    pub now: f64,
    pub onswitchto: EventHandler<()>,
    pub onsignin: EventHandler<()>,
    pub onremove: EventHandler<()>,
    pub ontryagain: EventHandler<()>,
    /// The turn that `ontryagain` starts is running.
    pub checking: bool,
}

/// How many percent of a window's time are over, or `None` for one with no fixed length.
fn elapsed_of_window(window: &RateLimitWindow, now: f64) -> Option<f64> {
    let duration = window.window_duration_seconds?;
    window_elapsed_percentage(window.resets_at.get(), duration.get(), now).map(js::round)
}

fn usage_line_key(line: &AccountUsageLine<'_>, index: usize) -> String {
    match line {
        AccountUsageLine::Live { window } => window.id.clone(),
        AccountUsageLine::NotStarted { shape }
        | AccountUsageLine::Unread { shape: Some(shape) } => shape.id.clone(),
        AccountUsageLine::Unread { shape: None } => format!("line-{index}"),
    }
}

/// A window's name, how much of it is used, and when it resets. Its cells are in the grid of the whole block.
fn usage_line(
    app: &crate::app::StatsAccountsApp,
    line: &AccountUsageLine<'_>,
    key: &str,
    now: f64,
) -> Element {
    let (state, shape, live) = match line {
        AccountUsageLine::Live { window } => (
            "live",
            Some((&window.icon_kind, &window.label)),
            Some(*window),
        ),
        AccountUsageLine::NotStarted { shape } => {
            ("not-started", Some((&shape.icon_kind, &shape.label)), None)
        }
        AccountUsageLine::Unread { shape } => (
            "unread",
            shape.map(|shape| (&shape.icon_kind, &shape.label)),
            None,
        ),
    };
    let is_not_started = matches!(line, AccountUsageLine::NotStarted { .. });
    let icon = shape
        .and_then(|(kind, _)| kind.known())
        .and_then(|kind| app.open.rate_limit_icon(kind));
    let label = shape.map_or_else(|| t!("Usage"), |(_, label)| rate_limit_window_label(label));
    let percent = match live {
        Some(window) => format!("{}%", js::round(window.used_percentage.get())),
        None if is_not_started => "0%".to_owned(),
        None => "-".to_owned(),
    };
    let percent_look = if is_not_started { "text-fg-faint" } else { "" };
    rsx! {
        div {
            key: "{key}",
            class: "contents",
            "data-testid": "account-usage-line",
            "data-usage-state": state,
            span { class: "flex items-center gap-1.5 whitespace-nowrap",
                if let Some(icon) = icon {
                    Icon { icon, size: 11.0, class: "flex-shrink-0 text-fg-faint" }
                }
                {label}
            }
            span { class: "flex min-w-0 items-center gap-1.5",
                if let Some(window) = live {
                    LiveTrack { limit_window: window.clone(), now }
                } else {
                    {app.open.rate_limit_track(None, now, "min-w-[40px] flex-1")}
                }
                span { class: "{ACCOUNT_USAGE_PERCENT_CELL_CLASS} text-right {percent_look}", {percent} }
            }
            span { class: ACCOUNT_USAGE_RESET_CELL_CLASS,
                if let Some(window) = live.filter(|window| window.resets_at > 0.0) {
                    ResetTime { resets_at: window.resets_at, now }
                } else if is_not_started {
                    span { class: "text-fg-faint", "data-testid": "account-usage-not-started",
                        {t!("Not started", context: "a usage window the account has not opened")}
                    }
                }
            }
        }
    }
}

#[component]
fn LiveTrack(limit_window: RateLimitWindow, now: f64) -> Element {
    let app = use_stats_accounts_app();
    let elapsed = elapsed_of_window(&limit_window, now);
    let tip = elapsed.map_or_else(String::new, |elapsed| {
        t!("{elapsed}% of the window has passed.", elapsed = elapsed)
    });
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: "flex min-w-[40px] flex-1 items-center", ..tip,
                    {app.open.rate_limit_track(Some(&limit_window), now, "w-full")}
                }
            },
        }
    }
}

#[component]
fn ResetTime(resets_at: Number, now: f64) -> Element {
    let app = use_stats_accounts_app();
    let moment = app.open.format_reset_moment(resets_at.get(), now);
    rsx! {
        Tooltip {
            label: app.open.format_reset_time(resets_at.get()),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: "flex min-w-0 items-center gap-1.5", ..tip,
                    Icon { icon: ROTATE_CCW, size: 11.0, class: "flex-shrink-0 text-fg-faint" }
                    span { class: "truncate", {moment.clone()} }
                }
            },
        }
    }
}

/// Whether it takes no new session now: not signed in, no plan, or a window that is used up.
fn is_account_skipped(account: &AgentAccount, now: f64) -> bool {
    account.status != AgentAccountStatus::Ok
        || live_rate_limit_windows(account.last_usage.as_deref().unwrap_or_default(), now)
            .iter()
            .any(|window| window.used_percentage >= 100.0)
}

fn status_label(status: Option<AgentAccountStatus>) -> String {
    match status {
        Some(AgentAccountStatus::SignedOut | AgentAccountStatus::Replaced) => t!("Not signed in"),
        Some(AgentAccountStatus::NoSubscription) => t!("No subscription"),
        Some(AgentAccountStatus::NotFound) => t!("File not found"),
        Some(AgentAccountStatus::LinkFailed) => t!("History not shared"),
        Some(AgentAccountStatus::Ok) | None => String::new(),
    }
}

fn last_part(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or_default()
}

/// What an account is called: its email, its key file, or what it is.
fn account_row_name(account: &AgentAccount, key_file_agent: bool, signed_out: bool) -> String {
    if let Some(email) = &account.email {
        return email.clone();
    }
    if let Some(path) = &account.key_file_path {
        return last_part(path).to_owned();
    }
    if account.kind == AgentAccountKind::Default {
        return if key_file_agent {
            t!("Own sign-in")
        } else {
            t!("Signed in on this machine")
        };
    }
    let folder_number = account.folder_path.as_deref().map(last_part);
    match folder_number.filter(|number| !signed_out && !number.is_empty()) {
        Some(number) => t!("Account {folderNumber}", folderNumber = number),
        None => t!("New account"),
    }
}

/// Why and since when the provider refuses the account. Empty when only its sign-in says it has no plan.
fn refusal_tip(account: &AgentAccount) -> String {
    let refused_at = account
        .refused_at
        .as_deref()
        .filter(|moment| !moment.is_empty());
    let since = refused_at.map(|moment| LocalTime::now().format_month_day_time(moment));
    let Some(since) = since.filter(|since| !since.is_empty()) else {
        return String::new();
    };
    let since = t!("Since {refusedSince}.", refusedSince = since);
    match account
        .refusal_text
        .as_deref()
        .filter(|text| !text.is_empty())
    {
        Some(text) => format!("{text} {since}"),
        None => since,
    }
}

/// What a row draws, with nothing of the drag, for the list and for what follows the pointer.
#[component]
fn AccountRowContent(row: AccountRowProps, grip: Element) -> Element {
    let app = use_stats_accounts_app();
    let AccountRowProps {
        account,
        now,
        onswitchto,
        ontryagain,
        checking,
        ..
    } = row.clone();
    let skipped = is_account_skipped(&account, now);
    let is_ok = account.status == AgentAccountStatus::Ok;
    let full = is_ok && skipped;
    let no_plan = account.status == AgentAccountStatus::NoSubscription;
    let muted = if full || no_plan { MUTED_CLASS } else { "" };
    let agent_name = agent_display_name(Some(&account.agent));
    let refusal_tip = if no_plan {
        refusal_tip(&account)
    } else {
        String::new()
    };
    let last_usage = account.last_usage.as_deref().unwrap_or_default();
    let frees_at = full
        .then(|| account_frees_at(last_usage, Number::new(now / 1000.0)))
        .flatten();
    let limit_tip = frees_at.map_or_else(String::new, |frees_at| {
        let moment = LocalTime::now().format_month_day_time(frees_at.get() * 1000.0);
        t!(
            "No usage left until {freesAtMoment}",
            freesAtMoment = moment
        )
    });
    let status = account.status.known();
    let signed_out = status.is_some_and(is_signed_out_status);
    let name = account_row_name(&account, row.key_file_agent, signed_out);
    let shows_usage = row.reports_usage && account.kind != AgentAccountKind::KeyFile && !signed_out;
    let live_windows = live_rate_limit_windows(last_usage, now);
    let lines = if shows_usage {
        account_usage_lines(
            &row.usage_windows,
            &live_windows,
            account.last_usage.is_some(),
            &account.absent_window_ids,
        )
    } else {
        Vec::new()
    };
    let is_own = account.kind == AgentAccountKind::Default;
    let offers_sign_in = signed_out
        && (account.kind == AgentAccountKind::Folder || (is_own && row.own_sign_in_available));
    let offers_remove = !is_own || row.own_removable;
    let plan = account
        .plan
        .clone()
        .filter(|plan| !plan.is_empty() && !no_plan);
    let key_count = account.key_names.len();
    rsx! {
        div {
            class: ACCOUNT_ROW_TOP_LINE_CLASS,
            "data-skipped": skipped.then_some(""),
            "data-full": full.then_some(""),
            "data-no-plan": no_plan.then_some(""),
            {grip}
            Tooltip {
                label: name.clone(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "min-w-0 truncate text-xs font-medium text-fg {muted}",
                        "data-testid": "account-name",
                        ..tip,
                        {name.clone()}
                    }
                },
            }
            if let Some(plan) = plan {
                span { class: "{TAG_CLASS} {muted}", {plan} }
            }
            if account.kind == AgentAccountKind::KeyFile && key_count > 0 {
                Tooltip {
                    label: account.key_names.join(", "),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "flex flex-shrink-0 items-center gap-1 text-[11px] text-fg-faint {muted}",
                            ..tip,
                            Icon { icon: KEY_ROUND, size: 11.0 }
                            {key_count.to_string()}
                        }
                    },
                }
            }
            if !is_ok {
                Tooltip {
                    label: refusal_tip,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: "inline-flex flex-shrink-0 items-center gap-1 whitespace-nowrap rounded border px-1.5 text-[11px] leading-4 text-warning",
                            border_color: tint(50),
                            background_color: tint(12),
                            "data-testid": "account-status",
                            ..tip,
                            Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 11.0, stroke_width: 2.5 }
                            {status_label(status)}
                        }
                    },
                }
            }
            if account.history_private {
                Tooltip {
                    label: t!("This account's folder is on another drive, so its prompt history stays its own."),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span { class: "{TAG_CLASS} {muted}", ..tip, {t!("Own prompt history")} }
                    },
                }
            }
            span { class: "flex-1" }
            if row.active {
                span {
                    class: ACTIVE_CLASS,
                    border_color: tint(55),
                    background_color: tint(10),
                    "data-testid": "account-active",
                    Icon { icon: CHECK, size: 13.0, stroke_width: 2.5 }
                    {t!("Active", context: "the account new sessions start on")}
                }
            } else if full {
                Tooltip {
                    label: limit_tip,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            class: LIMIT_SLOT_CLASS,
                            border_color: tint(55),
                            background_color: tint(10),
                            "data-testid": "account-limit-reached",
                            ..tip,
                            Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 12.0, class: "flex-shrink-0" }
                            {t!("Limit reached", context: "an account with no usage left")}
                        }
                    },
                }
            } else if no_plan {
                Tooltip {
                    label: if checking {
                        String::new()
                    } else {
                        t!("Runs one short turn to see if {agentName} takes this account again", agentName = agent_name)
                    },
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| ontryagain.call(()),
                            disabled: checking,
                            class: "{SWITCH_BUTTON_CLASS} disabled:cursor-default disabled:text-fg-muted disabled:hover:bg-transparent",
                            "data-testid": "account-try-again",
                            ..tip,
                            if checking {
                                span { class: "flex flex-shrink-0 animate-spin", aria_hidden: "true",
                                    Icon { icon: LOADER_CIRCLE, size: 12.0 }
                                }
                                {t!("Checking", context: "a check turn on an account is running")}
                            } else {
                                Icon { icon: ROTATE_CCW, size: 12.0 }
                                {t!("Try again", context: "check whether the provider takes an account again")}
                            }
                        }
                    },
                }
            } else if row.reorderable && is_ok {
                Tooltip {
                    label: if row.switch_moves_sessions {
                        t!("Running sessions move here too")
                    } else {
                        t!("Running sessions stay on their account")
                    },
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onswitchto.call(()),
                            class: SWITCH_BUTTON_CLASS,
                            "data-testid": "account-switch-to",
                            ..tip,
                            Icon { icon: ARROW_LEFT_RIGHT, size: 12.0 }
                            {t!("Switch to")}
                        }
                    },
                }
            }
            if offers_sign_in || offers_remove {
                AccountMenu {
                    offers_sign_in,
                    offers_remove,
                    onsignin: row.onsignin,
                    onremove: row.onremove,
                }
            } else if row.reorderable {
                // The menu's place, so the action of every row ends at one edge.
                span { class: "w-6 flex-shrink-0" }
            }
        }
        if !lines.is_empty() {
            div { class: "{ACCOUNT_USAGE_GRID_CLASS} {muted}",
                for (index , line) in lines.iter().enumerate() {
                    {usage_line(&app, line, &usage_line_key(line, index), now)}
                }
            }
        }
    }
}

#[component]
fn AccountMenu(
    offers_sign_in: bool,
    offers_remove: bool,
    onsignin: EventHandler<()>,
    onremove: EventHandler<()>,
) -> Element {
    rsx! {
        KebabMenu {
            label: t!("Account options"),
            icon: rsx! {
                Icon { icon: ELLIPSIS_VERTICAL, size: 16.0 }
            },
            trigger_class: "flex h-6 w-6 items-center justify-center rounded-md text-fg-muted hover:bg-surface-hover hover:text-fg focus:outline-none focus-visible:ring-1 focus-visible:ring-accent",
            trigger_test_id: "account-menu",
            draw: move |close: Callback<()>| rsx! {
                if offers_sign_in {
                    KebabMenuItem {
                        icon: rsx! {
                            Icon { icon: LOG_IN, size: 14.0 }
                        },
                        label: t!("Sign in"),
                        onclick: move |_| {
                            close.call(());
                            onsignin.call(());
                        },
                        test_id: "account-sign-in",
                    }
                }
                if offers_remove {
                    KebabMenuItem {
                        icon: rsx! {
                            Icon { icon: TRASH_2, size: 14.0 }
                        },
                        label: t!("Remove"),
                        destructive: true,
                        onclick: move |_| {
                            close.call(());
                            onremove.call(());
                        },
                        test_id: "account-remove",
                    }
                }
            },
        }
    }
}

/// An account in the list. It has to be in a `SortableList` with the account's id.
#[component]
pub fn AccountRow(props: AccountRowProps) -> Element {
    let item = use_drag_item(DragItemOptions {
        can_drag: props.order_editable,
        can_drop: props.order_editable,
        ..DragItemOptions::sortable(props.account.id.clone())
    });
    let mut attributes = item.node();
    let opacity = if item.is_dragging() { "0.4" } else { "1" };
    attributes.push(Attribute::new("opacity", opacity, Some("style"), false));
    attributes.sort_by_key(|attribute| attribute.name);
    let grip = if props.order_editable {
        rsx! {
            Tooltip {
                label: t!("Drag to reorder"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    div {
                        class: "flex h-6 w-5 flex-shrink-0 cursor-grab items-center justify-center text-fg-faint hover:text-fg-muted active:cursor-grabbing",
                        aria_label: t!("Reorder"),
                        "data-testid": "account-grip",
                        ..item.handle(),
                        ..tip,
                        Icon { icon: GRIP_VERTICAL, size: 14.0 }
                    }
                },
            }
        }
    } else {
        rsx! {}
    };
    rsx! {
        CardTile {
            class: "flex flex-col",
            test_id: "account-row-{props.account.id}",
            attributes,
            AccountRowContent { row: props, grip }
        }
    }
}

/// The row that follows the pointer while it is dragged.
#[component]
pub fn AccountRowOverlay(props: AccountRowProps) -> Element {
    rsx! {
        CardTile { class: "flex flex-col",
            AccountRowContent {
                row: props,
                grip: rsx! {
                    span { class: "flex h-6 w-5 flex-shrink-0 items-center justify-center text-fg-muted",
                        Icon { icon: GRIP_VERTICAL, size: 14.0 }
                    }
                },
            }
        }
    }
}

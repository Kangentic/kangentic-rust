//! The section with the pull request's checks: `ChangesPullRequestSection.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{OrUnknown, PRCheck, PRCheckStatus, PRChecks, PRMergeReadiness, Task};
use kangentic_ui_app::hooks::use_pr_checks::pr_fix_count;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{
    CountBadge, CountBadgeSize, CountBadgeTone, CountBadgeVariant,
};
use kangentic_ui_common::badges::pill::{TINTED_PILL_EDGE, TINTED_PILL_FILL};
use kangentic_ui_common::badges::pr_link::PrOpenButton;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::messages::open_external;
use kangentic_ui_kit::icon::{
    CHECK, CIRCLE_X, CLOCK, EXTERNAL_LINK, GIT_MERGE_CONFLICT, LOADER_CIRCLE, SEND,
};
use kangentic_ui_kit::{Icon, use_core};

use crate::changes_rail_section::{BodyHeight, ChangesRailSection};

const BODY_MAX_PX: f64 = 240.0;
const ROW_CLASS: &str = "group/pr-row w-full flex items-center gap-2 px-2 rounded text-xs text-left hover:bg-surface-hover transition-colors py-1.5 text-fg-secondary hover:text-fg";
const PASSED_ROW_CLASS: &str = "group/pr-row w-full flex items-center gap-2 px-2 rounded text-xs text-left hover:bg-surface-hover transition-colors py-1 text-fg-muted hover:text-fg-secondary";

/// A row that opens a page of the pull request's host.
#[component]
fn LinkRow(
    tip: String,
    url: String,
    class: &'static str,
    test_id: &'static str,
    /// The check's status, on a check's row.
    status: Option<String>,
    children: Element,
) -> Element {
    let core = use_core();
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| {
                let (core, url) = (core.clone(), url.clone());
                rsx! {
                    button {
                        r#type: "button",
                        class,
                        onclick: move |_| {
                            if !url.is_empty() {
                                open_external(&core, url.clone());
                            }
                        },
                        "data-testid": test_id,
                        "data-check-status": status.clone(),
                        ..tip,
                        {children.clone()}
                        Icon {
                            icon: EXTERNAL_LINK,
                            size: 11.0,
                            class: "ml-auto flex-shrink-0 opacity-0 group-hover/pr-row:opacity-60 group-focus-visible/pr-row:opacity-60",
                        }
                    }
                }
            },
        }
    }
}

/// The checks with this status, each as a row.
fn check_rows(checks: &[PRCheck], status: PRCheckStatus, glyph: &Element) -> Element {
    let checks: Vec<&PRCheck> = checks
        .iter()
        .filter(|check| check.status == status)
        .collect();
    let keys = unique_keys(checks.iter().map(|check| check.id.as_str()));
    rsx! {
        for (key , check) in keys.into_iter().zip(checks) {
            LinkRow {
                key: "{key}",
                tip: t!("Open {name} in browser", name = check.name.as_str()),
                url: check.url.clone(),
                class: ROW_CLASS,
                test_id: "changes-pr-row",
                status: check.status.as_str().to_owned(),
                {glyph.clone()}
                span { class: "min-w-0 truncate",
                    if let Some(group) = check.group.as_ref().filter(|group| !group.is_empty()) {
                        span { class: "text-fg-faint", "{group}" " / " }
                    }
                    {check.name.clone()}
                }
            }
        }
    }
}

/// How many of the checks passed. A skipped one does not count.
///
/// A check that runs turns a circle only in a closed section, because an open one has it in its row.
#[component]
pub fn ChecksProgressBadge(checks: Vec<PRCheck>, open: bool) -> Element {
    let count =
        |status: PRCheckStatus| checks.iter().filter(|check| check.status == status).count();
    let counted = checks.len() - count(PRCheckStatus::Skipped);
    if counted == 0 {
        return rsx! {};
    }
    let passed = count(PRCheckStatus::Passed);
    let (state, class) = if count(PRCheckStatus::Failed) > 0 {
        (
            "failed",
            "inline-flex h-[18px] flex-shrink-0 items-center gap-[3px] rounded-full border px-1.5 text-[11px] font-semibold leading-none tabular-nums select-none text-red-400",
        )
    } else if count(PRCheckStatus::Pending) > 0 {
        (
            "pending",
            "inline-flex h-[18px] flex-shrink-0 items-center gap-[3px] rounded-full border px-1.5 text-[11px] font-semibold leading-none tabular-nums select-none text-fg-muted",
        )
    } else {
        (
            "passed",
            "inline-flex h-[18px] flex-shrink-0 items-center gap-[3px] rounded-full border px-1.5 text-[11px] font-semibold leading-none tabular-nums select-none text-green-400",
        )
    };
    let (icon, icon_class) = match state {
        "failed" => (CIRCLE_X, "flex-shrink-0"),
        "pending" if open => (CLOCK, "flex-shrink-0"),
        "pending" => (LOADER_CIRCLE, "flex-shrink-0 animate-spin"),
        _ => (CHECK, "flex-shrink-0"),
    };
    rsx! {
        span {
            class,
            style: "background-color:{TINTED_PILL_FILL};border-color:{TINTED_PILL_EDGE}",
            "data-testid": "changes-pr-progress",
            "data-progress-state": state,
            Icon { icon, size: 10.0, class: icon_class }
            span { class: "[text-box:trim-both_cap_alphabetic]", "{passed}" "/" "{counted}" }
        }
    }
}

#[component]
pub fn ChangesPullRequestSection(
    task: Task,
    checks: Option<PRChecks>,
    open: bool,
    on_toggle: EventHandler<()>,
    /// Whether the problems are on their way to the agent.
    sending: bool,
    on_send: EventHandler<()>,
) -> Element {
    let pr_fixes = pr_fix_count(Some(&task), checks.as_ref());
    let sign_in_host = checks
        .as_ref()
        .and_then(|checks| checks.sign_in_required.as_ref())
        .map(|required| required.host.clone());
    let checks_page_url = checks
        .as_ref()
        .and_then(|checks| checks.checks_page_url.clone())
        .filter(|url| !url.is_empty());
    let all = checks.map(|checks| checks.checks).unwrap_or_default();
    let has_failed = all
        .iter()
        .any(|check| check.status == PRCheckStatus::Failed);
    let passed_count = all
        .iter()
        .filter(|check| check.status == PRCheckStatus::Passed)
        .count();
    let conflicting =
        task.pr_merge_readiness == Some(OrUnknown::Known(PRMergeReadiness::Conflicting));
    let base = task.base_branch.filter(|base| !base.is_empty());
    let pr_url = task.pr_url.filter(|url| !url.is_empty());
    let failed_glyph = rsx! {
        Icon { icon: CIRCLE_X, size: 12.0, class: "flex-shrink-0 text-red-400" }
    };
    let pending_glyph = rsx! {
        Icon { icon: LOADER_CIRCLE, size: 12.0, class: "flex-shrink-0 animate-spin text-fg-muted" }
    };
    let trailing = if pr_fixes > 0 {
        rsx! {
            span { "aria-hidden": "true", class: "flex flex-shrink-0",
                CountBadge {
                    count: pr_fixes,
                    variant: CountBadgeVariant::Solid,
                    size: CountBadgeSize::Xs,
                    tone: CountBadgeTone::Danger,
                    test_id: "changes-pr-fix-count",
                }
            }
            span { class: "sr-only",
                {t!("{prFixes, plural, one {# problem on the PR} other {# problems on the PR}}", prFixes = pr_fixes)}
            }
        }
    } else {
        rsx! {
            ChecksProgressBadge { checks: all.clone(), open }
        }
    };
    let actions = pr_url.clone().map(|pr_url| {
        rsx! {
            PrOpenButton {
                pr_url,
                pr_number: task.pr_number,
                pr_state: task.pr_state.clone(),
                pr_merge_readiness: task.pr_merge_readiness.clone(),
                task_id: task.id.clone(),
                test_id: "changes-pr-open",
                class: "h-full w-7 flex-shrink-0 justify-end pr-3",
            }
        }
    });
    rsx! {
        ChangesRailSection {
            open,
            on_toggle,
            label: rsx! {
                {t!("Pull request")}
            },
            trailing,
            actions,
            collapsible: !all.is_empty() || conflicting || sign_in_host.is_some(),
            test_id_prefix: "changes-pr",
            body_height: BodyHeight::Content,
            max_body_height: BODY_MAX_PX,
            div {
                class: "flex flex-col gap-0.5 px-1 pb-1.5 pt-0.5",
                "data-testid": "changes-pr-body",
                if let Some(url) = pr_url.filter(|_| conflicting) {
                    LinkRow {
                        tip: t!("Open the pull request in browser"),
                        url,
                        class: ROW_CLASS,
                        test_id: "changes-pr-conflict",
                        Icon { icon: GIT_MERGE_CONFLICT, size: 12.0, class: "flex-shrink-0 text-red-400" }
                        span { class: "min-w-0 truncate",
                            if let Some(base) = base {
                                {t!("Conflicts with {base}", base = base)}
                            } else {
                                {t!("Conflicts with the base branch")}
                            }
                        }
                    }
                }
                {check_rows(&all, PRCheckStatus::Failed, &failed_glyph)}
                if has_failed || conflicting {
                    div { class: "flex py-1",
                        button {
                            r#type: "button",
                            onclick: move |_| on_send.call(()),
                            disabled: sending,
                            class: "w-full inline-flex h-[26px] items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-edge/50 bg-surface-hover/30 px-2.5 text-xs text-fg-secondary transition-colors hover:border-edge hover:bg-surface-hover hover:text-fg disabled:cursor-default disabled:opacity-60 disabled:hover:border-edge/50 disabled:hover:bg-surface-hover/30 disabled:hover:text-fg-secondary",
                            "data-testid": "changes-pr-send",
                            if sending {
                                Icon { icon: LOADER_CIRCLE, size: 12.0, class: "flex-shrink-0 animate-spin" }
                                {t!("Sending...")}
                            } else {
                                Icon { icon: SEND, size: 12.0, class: "flex-shrink-0 opacity-70" }
                                {t!("Send to agent")}
                            }
                        }
                    }
                }
                {check_rows(&all, PRCheckStatus::Pending, &pending_glyph)}
                if let Some(host) = sign_in_host.filter(|host| !host.is_empty()) {
                    p {
                        class: "px-2 py-1 text-xs text-fg-muted",
                        "data-testid": "changes-pr-sign-in",
                        {t!("Connect {signInHost} in Backlog > Import Tasks", signInHost = host)}
                    }
                }
                if let Some(url) = checks_page_url.filter(|_| passed_count > 0) {
                    LinkRow {
                        tip: t!("Open all checks in browser"),
                        url,
                        class: PASSED_ROW_CLASS,
                        test_id: "changes-pr-passed",
                        Icon { icon: CHECK, size: 12.0, class: "flex-shrink-0 text-green-400" }
                        span {
                            {t!("{passedCount} passed", passedCount = passed_count)}
                        }
                    }
                }
            }
        }
    }
}

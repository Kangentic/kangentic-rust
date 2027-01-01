use crate::use_live_usage_aggregate::use_live_usage_aggregate;
use dioxus::prelude::*;
use kangentic_i18n::{ListForm, Locale, format_number, join_list, language, t};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    Number, OrUnknown, UsageDashboardStats, UsageKpis, UsageStatsScopeKind, UsageTimePeriod,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CIRCLE_DOLLAR_SIGN, FILE_DIFF, FILES, FLAME, HASH, HOURGLASS, IconData, LIST_COLLAPSE, ORBIT,
    RECYCLE, SQUARE_TERMINAL, TRENDING_DOWN, TRENDING_UP, WRENCH,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::usage_dashboard::UsageMetricMode;
use kangentic_ui_utils_board::format::agent_display_name::agent_short_name;
use kangentic_ui_utils_board::format::format_session::{format_cost, format_duration};
use kangentic_ui_utils_board::format::format_tokens::format_token_count;

use super::charts::kng_sparkline::KngSparkline;
use super::charts::number::text;
use super::compact_tile::{CompactTile, signed_percent};
use super::use_stats_data::{
    DisplayCost, LiveScope, TimePoint, delta_percent, resolve_cache_read_share,
    resolve_covered_average_ms, resolve_display_cost, resolve_token_buckets,
    select_live_session_ids,
};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;

/// What a change is measured against.
fn delta_baseline_label(period: &OrUnknown<UsageTimePeriod>) -> String {
    match period.known() {
        Some(UsageTimePeriod::Live) => t!("vs prior 2h"),
        Some(UsageTimePeriod::Today) => t!("vs yesterday"),
        Some(UsageTimePeriod::Week) => t!("vs last week"),
        Some(UsageTimePeriod::Month) => t!("vs last month"),
        Some(UsageTimePeriod::All) | None => String::new(),
    }
}

/// A count with its separators, which are English in every language.
fn counted(count: f64) -> String {
    format_number(Locale::En, count)
}

#[component]
fn HeroContextLine(
    #[props(!optional)] sub: Option<String>,
    #[props(!optional)] delta: Option<f64>,
    baseline: String,
) -> Element {
    let sub = sub.filter(|sub| !sub.is_empty());
    let delta = delta.filter(|_| !baseline.is_empty());
    let is_up = delta.unwrap_or(0.0) >= 0.0;
    rsx! {
        div { class: "flex items-center gap-1.5 h-5 mt-1 min-w-0 text-[11px] tabular-nums",
            if let Some(sub) = sub {
                span { class: "truncate rounded-full bg-surface-hover/40 px-2 py-0.5 text-fg-muted", {sub} }
            }
            if let Some(delta) = delta {
                span {
                    class: if is_up {
                        "inline-flex items-center gap-1 flex-shrink-0 rounded-full px-2 py-0.5 bg-attention/10 text-attention"
                    } else {
                        "inline-flex items-center gap-1 flex-shrink-0 rounded-full px-2 py-0.5 bg-active/10 text-active"
                    },
                    Icon { icon: if is_up { TRENDING_UP } else { TRENDING_DOWN }, size: 12.0 }
                    {signed_percent(delta)}
                    span { class: "text-fg-faint", {baseline} }
                }
            }
        }
    }
}

/// A large tile with a line of its values over time.
#[component]
fn HeroTile(
    label: String,
    icon: IconData,
    value: String,
    #[props(default)] value_suffix: Option<String>,
    #[props(!optional)] sub: Option<String>,
    tip: String,
    #[props(!optional)] delta: Option<f64>,
    delta_baseline: String,
    spark: Vec<TimePoint>,
    /// What the value belongs to. Another one shows its value with no pulse.
    reset_key: String,
    test_id: &'static str,
    animate: bool,
    loading: bool,
) -> Element {
    let pulse = use_stats_accounts_app()
        .open
        .use_value_pulse(&value, &reset_key);
    let value_suffix = value_suffix.filter(|_| !loading);
    let (sub, delta) = (sub.filter(|_| !loading), delta.filter(|_| !loading));
    rsx! {
        Tooltip {
            label: if loading { String::new() } else { tip },
            draw: move |tip: Vec<Attribute>| {
                let pulse = pulse.clone();
                rsx! {
                    div {
                        class: "bg-surface-raised border border-edge rounded-lg px-4 pt-3 pb-2 flex flex-col",
                        aria_busy: loading.then_some("true"),
                        "data-testid": test_id,
                        ..tip,
                        div { class: "flex items-center gap-1.5 text-fg-muted",
                            span { class: "flex-shrink-0", aria_hidden: "true",
                                Icon { icon: icon.clone(), size: 14.0 }
                            }
                            span { class: "text-[11px] uppercase tracking-wider", "{label}" }
                        }
                        div { class: "flex items-baseline gap-1 mt-1",
                            span {
                                onmounted: move |event| pulse.keep(&event),
                                class: "text-3xl font-semibold text-fg tabular-nums",
                                "data-testid": "{test_id}-value",
                                if loading {
                                    span {
                                        class: "inline-block h-[26px] w-[120px] rounded bg-surface-hover animate-pulse align-middle",
                                        aria_hidden: "true",
                                    }
                                } else {
                                    "{value}"
                                }
                            }
                            if let Some(value_suffix) = &value_suffix {
                                span { class: "text-sm text-fg-muted", "{value_suffix}" }
                            }
                        }
                        HeroContextLine { sub: sub.clone(), delta, baseline: delta_baseline.clone() }
                        div { class: "flex-1 min-h-8 mt-1.5",
                            KngSparkline {
                                points: spark.clone(),
                                color_var: "--kng-accent",
                                class: "h-full w-full",
                                animate,
                            }
                        }
                    }
                }
            },
        }
    }
}

/// The tooltip of the subagents, which names the agents that report none.
fn subagent_tip(kpis: Option<&UsageKpis>, blind_agents: &[String]) -> String {
    let blind_count = blind_agents.len() as f64;
    let names: Vec<_> = blind_agents
        .iter()
        .map(|agent| agent_short_name(Some(agent)))
        .collect();
    let blind_label = join_list(language(), ListForm::And, &names);
    let Some(kpis) = kpis.filter(|kpis| kpis.subagent_turn_count.get() > 0.0) else {
        return if blind_agents.is_empty() {
            t!("No subagent turns recorded in this range")
        } else {
            t!(
                "{blindAgentCount, plural, one {{blindLabel} does not report subagent usage, so fan-outs in this range cannot be counted.} other {{blindLabel} do not report subagent usage, so fan-outs in this range cannot be counted.}}",
                blindAgentCount = blind_count,
                blindLabel = blind_label
            )
        };
    };
    let mut parts = vec![
        t!(
            "Fresh input and output from {subagentTurnCountText} subagent turn(s). The Tokens tile is main-thread only, so these are on top of it; the session's reported Cost already covers them.",
            subagentTurnCountText = counted(kpis.subagent_turn_count.get())
        ),
        t!(
            "{subagentCacheReadText} cache read.",
            subagentCacheReadText = format_token_count(kpis.subagent_cache_read_tokens.get())
        ),
    ];
    let nested_count = kpis.subagent_nested_count.get();
    if nested_count > 0.0 {
        parts.push(t!(
            "{nestedCount, plural, one {{nestedCountText} of {subagentTotalText} was spawned by another subagent.} other {{nestedCountText} of {subagentTotalText} were spawned by another subagent.}}",
            nestedCount = nested_count,
            nestedCountText = text(nested_count),
            subagentTotalText = text(kpis.subagent_count.get())
        ));
    }
    if !blind_agents.is_empty() {
        parts.push(t!(
            "{blindAgentCount, plural, one {Excludes {blindLabel}, which does not report subagent usage.} other {Excludes {blindLabel}, which do not report subagent usage.}}",
            blindAgentCount = blind_count,
            blindLabel = blind_label
        ));
    }
    parts.join(" ")
}

/// The tiles over the charts: three large ones and a strip of eight.
#[component]
pub fn KpiTiles(
    #[props(!optional)] payload: Option<Shared<UsageDashboardStats>>,
    period: OrUnknown<UsageTimePeriod>,
    scope_kind: UsageStatsScopeKind,
    #[props(!optional)] effective_project_id: Option<String>,
    /// Whether the sessions that run now count too.
    include_live: bool,
    has_custom_window: bool,
    metric: UsageMetricMode,
    token_sparkline: Vec<TimePoint>,
    cost_sparkline: Vec<TimePoint>,
    burn_sparkline: Vec<TimePoint>,
    animate: bool,
    loading: bool,
) -> Element {
    let app = use_stats_accounts_app();
    let live_scope = LiveScope {
        include_live,
        scope_kind,
        effective_project_id: effective_project_id.clone(),
    };
    let live_session_ids = use_store(&app.sessions, move |state| {
        select_live_session_ids(state.sessions.iter().map(|session| &**session), &live_scope)
    });
    let live_session_count = live_session_ids.len();
    let live = use_live_usage_aggregate(&app.sessions, live_session_ids);

    let stats = payload.as_deref();
    let kpis = stats.map(|stats| &stats.kpis);
    let previous = stats.and_then(|stats| stats.previous_kpis.as_ref());
    let of = |count: fn(&UsageKpis) -> Number| kpis.map_or(0.0, |kpis| count(kpis).get());
    let before = |count: fn(&UsageKpis) -> Number| previous.map(|kpis| count(kpis).get());
    let is_live = period == UsageTimePeriod::Live && include_live;

    let display_cost = resolve_display_cost(DisplayCost {
        is_live_period: is_live,
        ledger_cost_usd: of(|kpis| kpis.total_cost_usd),
        live_ledger_baseline_cost_usd: stats
            .map_or(0.0, |stats| stats.live_ledger_baseline.cost_usd.get()),
        live_overlay_cost_usd: live.cost,
    });
    let cost_known = kpis.is_some_and(|kpis| kpis.cost_known) || live.cost > 0.0;
    let design_agents = stats
        .filter(|_| !is_live)
        .and_then(|stats| stats.design_agents.as_ref());
    let design_agent_cost =
        design_agents.map_or(0.0, |design_agents| design_agents.totals.cost_usd.get());
    let cost_sub = if design_agent_cost > 0.0 {
        let designers = format_cost(design_agent_cost);
        Some(t!(
            "incl. {designAgentCostText} Designers",
            designAgentCostText = designers
        ))
    } else {
        cost_known.then(|| t!("API-equivalent"))
    };

    let tokens = resolve_token_buckets(kpis);
    let shown_tokens = tokens.fresh_input_tokens + tokens.output_tokens;
    let cache_read_share = resolve_cache_read_share(&tokens);
    let cache_write_text = format_token_count(tokens.cache_creation_tokens);
    let cache_read_text = format_token_count(tokens.cache_read_tokens);
    let fresh_input_text = format_token_count(tokens.fresh_input_tokens);
    // Set when the range starts before the first turn that was counted.
    let partial_from = stats.and_then(|stats| {
        let earliest = stats.earliest_turn_ms?;
        (stats.range_start_ms < earliest).then_some(earliest)
    });
    let tokens_tip = if tokens.has_tokens {
        let mut parts = vec![t!(
            "Fresh input and output on the main thread. {cacheWriteText} cache write and {cacheReadText} cache read are counted separately and priced differently.",
            cacheWriteText = &cache_write_text,
            cacheReadText = &cache_read_text
        )];
        if let Some(earliest) = partial_from {
            parts.push(t!(
                "Per-turn capture starts {captureStart}, so this covers less of the range than Cost does.",
                captureStart = LocalTime::now().format_date(earliest.get())
            ));
        }
        parts.join(" ")
    } else {
        t!("No per-turn token data recorded in this range")
    };

    let usd_per_hour = kpis
        .filter(|_| cost_known)
        .and_then(|kpis| kpis.burn_rate_usd_per_hour)
        .map(Number::get);
    let tokens_per_hour = kpis
        .and_then(|kpis| kpis.burn_rate_tokens_per_hour)
        .map(Number::get);
    let burn_usd = usd_per_hour.filter(|_| metric == UsageMetricMode::Cost);
    let tokens_per_hour_text = tokens_per_hour.map(|tokens| format_token_count(js::round(tokens)));
    let (burn_value, burn_suffix, burn_sub) = if let Some(usd) = burn_usd {
        let sub = tokens_per_hour_text
            .as_ref()
            .map(|tokens| t!("{tokensPerHourText} tokens/hr", tokensPerHourText = tokens));
        let suffix = t!("/hr", context: "per hour, after a cost");
        (format_cost(usd), Some(suffix), sub)
    } else {
        let sub =
            usd_per_hour.map(|usd| t!("{usdPerHourText}/hr", usdPerHourText = format_cost(usd)));
        let suffix = tokens_per_hour_text.as_ref().map(|_| t!("tokens/hr"));
        (
            tokens_per_hour_text.unwrap_or_else(|| "-".to_owned()),
            suffix,
            sub,
        )
    };

    let delta_baseline = if previous.is_none() {
        String::new()
    } else if has_custom_window {
        t!("vs preceding window")
    } else {
        delta_baseline_label(&period)
    };
    let delta_of = |count: fn(&UsageKpis) -> Number| delta_percent(of(count), before(count));
    let burn_delta = match burn_usd {
        Some(usd) => delta_percent(
            usd,
            previous
                .and_then(|kpis| kpis.burn_rate_usd_per_hour)
                .map(Number::get),
        ),
        None => delta_percent(
            tokens_per_hour.unwrap_or(0.0),
            previous
                .and_then(|kpis| kpis.burn_rate_tokens_per_hour)
                .map(Number::get),
        ),
    };

    let subagent_tokens =
        of(|kpis| kpis.subagent_input_tokens) + of(|kpis| kpis.subagent_output_tokens);
    let has_subagent_turns = of(|kpis| kpis.subagent_turn_count) > 0.0;
    let subagent_count = of(|kpis| kpis.subagent_count);
    let subagent_sub = has_subagent_turns.then(|| {
        t!(
            "{subagentCount, plural, one {{subagentCountText} subagent} other {{subagentCountText} subagents}}",
            subagentCount = subagent_count,
            subagentCountText = counted(subagent_count)
        )
    });
    let subagent_delta = delta_percent(
        subagent_tokens,
        previous.map(|kpis| kpis.subagent_input_tokens.get() + kpis.subagent_output_tokens.get()),
    );
    let blind_agents = stats.map_or(&[][..], |stats| &stats.subagent_blind_agents);

    let covered_sessions = of(|kpis| kpis.active_sessions_covered);
    let average = |kpis: &UsageKpis, total: Number| {
        resolve_covered_average_ms(total.get(), kpis.active_sessions_covered.get())
    };
    let avg_active_ms = kpis.and_then(|kpis| average(kpis, kpis.active_ms));
    let avg_waiting_ms = kpis.and_then(|kpis| average(kpis, kpis.waiting_ms));
    let avg_active_delta = delta_percent(
        avg_active_ms.unwrap_or(0.0),
        previous.and_then(|kpis| average(kpis, kpis.active_ms)),
    );
    let avg_active_sub = avg_active_ms.map(|_| match avg_waiting_ms {
        Some(waiting) => t!(
            "{avgWaitingText} waiting",
            avgWaitingText = format_duration(waiting)
        ),
        None => t!(
            "over {coveredSessionsCompact} sessions",
            coveredSessionsCompact = format_token_count(covered_sessions)
        ),
    });
    let compactions = kpis
        .map(|kpis| kpis.compaction_count.get())
        .filter(|count| *count > 0.0);

    let reset_key = {
        let project = effective_project_id.as_deref().unwrap_or("all");
        let range = match stats {
            _ if include_live => "base".to_owned(),
            Some(stats) => stats.range_start_ms.to_string(),
            None => "drill".to_owned(),
        };
        let read = if loading { "awaiting" } else { "read" };
        format!("{}:{project}:{period}:{range}:{read}", scope_kind.as_str())
    };
    let small = |icon: IconData| {
        rsx! {
            Icon { icon, size: 14.0 }
        }
    };
    let lines_added = format_token_count(of(|kpis| kpis.lines_added));
    let lines_removed = format_token_count(of(|kpis| kpis.lines_removed));
    rsx! {
        div { class: "flex flex-col gap-2", "data-testid": "kpi-tiles",
            div { class: "grid grid-cols-1 md:grid-cols-3 gap-2",
                HeroTile {
                    label: t!("Tokens"),
                    icon: HASH,
                    value: if tokens.has_tokens { format_token_count(shown_tokens) } else { "-".to_owned() },
                    sub: tokens
                        .has_tokens
                        .then(|| {
                            t!(
                                "{freshInputText} in / {outputText} out", freshInputText = &
                                fresh_input_text, outputText = format_token_count(tokens.output_tokens)
                            )
                        }),
                    tip: tokens_tip,
                    delta: delta_percent(
                        shown_tokens,
                        previous.map(|kpis| kpis.turn_input_tokens.get() + kpis.turn_output_tokens.get()),
                    ),
                    delta_baseline: delta_baseline.clone(),
                    spark: token_sparkline,
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-tokens",
                    animate,
                }
                HeroTile {
                    label: t!("Cost"),
                    icon: CIRCLE_DOLLAR_SIGN,
                    value: format_cost(display_cost),
                    sub: cost_sub,
                    tip: if cost_known {
                        t!(
                            "Priced at API list rates from the tokens each agent reported. Not what a subscription was billed."
                        )
                    } else {
                        t!("No cost reported by agents in this range")
                    },
                    delta: delta_percent(display_cost, before(|kpis| kpis.total_cost_usd)),
                    delta_baseline: delta_baseline.clone(),
                    spark: cost_sparkline,
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-cost",
                    animate,
                }
                HeroTile {
                    label: t!("Burn Rate"),
                    icon: FLAME,
                    value: burn_value,
                    value_suffix: burn_suffix,
                    sub: burn_sub,
                    tip: t!(
                        "Cost and main-thread tokens averaged over the whole selected range, idle time included. Both lines use the same hours, so each one times the range reproduces the tile above it."
                    ),
                    delta: burn_delta,
                    delta_baseline: delta_baseline.clone(),
                    spark: burn_sparkline,
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-burn-rate",
                    animate,
                }
            }
            div { class: "grid grid-cols-8 gap-2", "data-testid": "kpi-compact-strip",
                CompactTile {
                    label: t!("Sessions"),
                    icon: small(SQUARE_TERMINAL),
                    value: counted(of(|kpis| kpis.session_count)),
                    sub: (live_session_count > 0)
                        .then(|| t!("{liveSessionCount} active now", liveSessionCount = live_session_count)),
                    tip: t!("CLI invocations, counting each resume of a conversation separately"),
                    delta: delta_of(|kpis| kpis.session_count),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-sessions",
                }
                CompactTile {
                    label: t!("Tool Calls"),
                    icon: small(WRENCH),
                    value: format_token_count(of(|kpis| kpis.tool_call_count)),
                    delta: delta_of(|kpis| kpis.tool_call_count),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-tool-calls",
                }
                CompactTile {
                    label: t!("Lines"),
                    icon: small(FILE_DIFF),
                    value: "+{lines_added} / -{lines_removed}",
                    value_node: rsx! {
                        span { class: "text-green-400/70", "+{lines_added}" }
                        " / "
                        span { class: "text-red-400/70", "-{lines_removed}" }
                    },
                    delta: delta_percent(
                        of(|kpis| kpis.lines_added) + of(|kpis| kpis.lines_removed),
                        previous.map(|kpis| kpis.lines_added.get() + kpis.lines_removed.get()),
                    ),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-lines",
                }
                CompactTile {
                    label: t!("Files"),
                    icon: small(FILES),
                    value: format_token_count(of(|kpis| kpis.files_changed)),
                    delta: delta_of(|kpis| kpis.files_changed),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-files",
                }
                CompactTile {
                    label: t!("Cache Reads"),
                    icon: small(RECYCLE),
                    value: cache_read_share
                        .map_or_else(|| "-".to_owned(), |share| format!("{}%", text(js::round(share * 100.0)))),
                    sub: cache_read_share
                        .map(|_| t!("{cacheReadText} read", cacheReadText = &cache_read_text)),
                    tip: if cache_read_share.is_some() {
                        t!(
                            "Cache read as a share of all input: {cacheReadText} read against {cacheWriteText} written and {freshInputText} fresh.",
                            cacheReadText = &cache_read_text, cacheWriteText = &cache_write_text,
                            freshInputText = &fresh_input_text
                        )
                    } else {
                        t!("Not reported by these agents in this range")
                    },
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-cache",
                }
                CompactTile {
                    label: t!("Subagents"),
                    icon: small(ORBIT),
                    value: if has_subagent_turns { format_token_count(subagent_tokens) } else { "-".to_owned() },
                    sub: subagent_sub,
                    tip: subagent_tip(kpis, blind_agents),
                    delta: subagent_delta.filter(|_| has_subagent_turns),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-subagents",
                }
                CompactTile {
                    label: t!("Compactions"),
                    icon: small(LIST_COLLAPSE),
                    value: compactions.map_or_else(|| "-".to_owned(), text),
                    tip: if compactions.is_some() {
                        t!("Context compactions across the range")
                    } else {
                        t!("None reported by these agents in this range")
                    },
                    delta: compactions.and_then(|_| delta_of(|kpis| kpis.compaction_count)),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-compactions",
                }
                CompactTile {
                    label: t!("Avg Active"),
                    icon: small(HOURGLASS),
                    value: avg_active_ms.map_or_else(|| "-".to_owned(), format_duration),
                    sub: avg_active_sub,
                    tip: if avg_active_ms.is_some() {
                        t!(
                            "Time the agent was working per session, and under it the time it waited on you. Covers the {coveredSessionsText} session(s) with activity tracking in this range, which is fewer than the Sessions tile counts.",
                            coveredSessionsText = counted(covered_sessions)
                        )
                    } else {
                        t!("No activity tracking recorded in this range")
                    },
                    delta: avg_active_delta.filter(|_| avg_active_ms.is_some()),
                    delta_baseline: delta_baseline.clone(),
                    reset_key: reset_key.clone(),
                    loading,
                    test_id: "kpi-avg-session",
                }
            }
        }
    }
}

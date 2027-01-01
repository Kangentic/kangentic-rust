//! The cards on the left of the map: what is on it, how it is divided, how it is drawn and what the index holds:
//! `KnowledgeGraphControls.tsx`.

use std::collections::BTreeSet;

use dioxus::prelude::*;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_content::retrieval::task_fields::task_outcome_label;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    KnowledgeGraphCoverageSummary, KnowledgeGraphGranularity, KnowledgeGraphIndexSummary,
    KnowledgeGraphNodeOutcome, Number,
};
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{FUNNEL, LAND_PLOT, SEARCH, SLIDERS_HORIZONTAL, X};
use kangentic_ui_settings_panel::settings::shared::{Select, SelectOption};
use serde::{Deserialize, Serialize};

use crate::knowledge_graph_canvas::color_mode_availability::KnowledgeGraphColorMode;
use crate::knowledge_graph_canvas::knowledge_graph_scene::cluster_hue;
use crate::panel::knowledge_graph_index_card::KnowledgeGraphIndexCard;
use crate::panel::panel_card::{CARD_CLASS, GroupLabel, SectionHeader};

/// How long ago a conversation may have been active last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KnowledgeGraphTimeWindow {
    #[default]
    #[serde(rename = "any")]
    Any,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    Days90,
}

/// The shortest of the windows. With nothing older on the map none of them leaves anything out.
pub const NARROWEST_WINDOW_DAYS: u32 = 30;

impl KnowledgeGraphTimeWindow {
    const ALL: [Self; 3] = [Self::Any, Self::Days30, Self::Days90];

    #[must_use]
    pub const fn days(self) -> Option<u32> {
        match self {
            Self::Any => None,
            Self::Days30 => Some(NARROWEST_WINDOW_DAYS),
            Self::Days90 => Some(90),
        }
    }

    const fn label(self) -> Message {
        match self {
            Self::Any => msg!("Any"),
            Self::Days30 => msg!("30 days"),
            Self::Days90 => msg!("90 days"),
        }
    }

    const fn full_name(self) -> Message {
        match self {
            Self::Any => msg!("Any time"),
            Self::Days30 => msg!("Last 30 days"),
            Self::Days90 => msg!("Last 90 days"),
        }
    }

    const fn test_id(self) -> &'static str {
        match self {
            Self::Any => "knowledge-graph-filter-since-any",
            Self::Days30 => "knowledge-graph-filter-since-30d",
            Self::Days90 => "knowledge-graph-filter-since-90d",
        }
    }
}

/// What the map leaves out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KnowledgeGraphFacets {
    /// The regions that are switched off. All others show, the ones a later map brings too.
    pub hidden_regions: BTreeSet<usize>,
    pub since: KnowledgeGraphTimeWindow,
    /// `None` is any.
    pub outcome: Option<KnowledgeGraphNodeOutcome>,
}

impl KnowledgeGraphFacets {
    /// Whether nothing is left out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What the filters can leave out of this map. One that would leave out nothing is off and says why.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacetAvailability {
    pub since: bool,
    /// On the map, and not on all of it.
    pub outcomes: Vec<KnowledgeGraphNodeOutcome>,
    /// On the map.
    pub present_outcomes: Vec<KnowledgeGraphNodeOutcome>,
}

pub const OUTCOME_ORDER: [KnowledgeGraphNodeOutcome; 2] = [
    KnowledgeGraphNodeOutcome::Done,
    KnowledgeGraphNodeOutcome::Active,
];

/// The color modes in the order they are listed, each with its name and what it shows.
const COLOR_OPTIONS: [(KnowledgeGraphColorMode, &str, Message, Message); 6] = [
    (
        KnowledgeGraphColorMode::Cluster,
        "cluster",
        msg!("Topic"),
        msg!("Color by the region of the map each conversation sits in"),
    ),
    (
        KnowledgeGraphColorMode::Recency,
        "recency",
        msg!("Recency"),
        msg!("Warm is recent, cool is old - shows where your attention has moved"),
    ),
    (
        KnowledgeGraphColorMode::Outcome,
        "outcome",
        msg!("Status"),
        msg!("Green is done, amber is still open on the board, grey has no task"),
    ),
    (
        KnowledgeGraphColorMode::Size,
        "size",
        msg!("Length"),
        msg!(
            "How much transcript the conversation holds: warm and bright is long, deep indigo is short. This is text, not time or money - a long conversation is often a cheap one"
        ),
    ),
    (
        KnowledgeGraphColorMode::Duration,
        "duration",
        msg!("Duration"),
        msg!(
            "How long the conversation ran for in wall time: warm and bright is slow, deep indigo is quick. A brief conversation can still be a slow one"
        ),
    ),
    (
        KnowledgeGraphColorMode::Cost,
        "cost",
        msg!("Cost"),
        msg!(
            "What the conversation cost to run: warm and bright is expensive, deep indigo is cheap. Conversations with no recorded cost draw at the cheap end"
        ),
    ),
];

const fn granularity_texts(granularity: KnowledgeGraphGranularity) -> (Message, Message) {
    match granularity {
        KnowledgeGraphGranularity::Coarse => (msg!("Coarse"), msg!("Fewer, broader regions")),
        KnowledgeGraphGranularity::Balanced => (
            msg!("Balanced"),
            msg!("The default: regions of roughly 10 to 26 conversations"),
        ),
        KnowledgeGraphGranularity::Fine => (msg!("Fine"), msg!("More, narrower regions")),
    }
}

/// With this many regions the list gets a filter.
const REGION_FILTER_MIN: usize = 12;

/// A region in the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RegionEntry {
    pub id: usize,
    pub label: String,
    pub count: usize,
    /// The project it is of, when the map shows several.
    pub group: Option<String>,
}

/// The regions whose name has the text in it. A short list is never filtered.
#[must_use]
pub fn listed_regions(regions: &[RegionEntry], query: &str) -> Vec<RegionEntry> {
    let query = trim(query).to_lowercase();
    let is_listed = |region: &&RegionEntry| {
        regions.len() < REGION_FILTER_MIN || region.label.to_lowercase().contains(&query)
    };
    regions.iter().filter(is_listed).cloned().collect()
}

/// Neighbors of one project under its name.
fn region_groups(regions: Vec<RegionEntry>) -> Vec<(Option<String>, Vec<RegionEntry>)> {
    let mut groups: Vec<(Option<String>, Vec<RegionEntry>)> = Vec::new();
    for region in regions {
        match groups.last_mut() {
            Some((name, members)) if *name == region.group => members.push(region),
            _ => groups.push((region.group.clone(), vec![region])),
        }
    }
    groups
}

#[component]
fn RegionRow(region: RegionEntry, is_on: bool, ontoggle: EventHandler<()>) -> Element {
    let RegionEntry {
        id, label, count, ..
    } = region;
    #[expect(clippy::cast_precision_loss, reason = "there are a few dozen regions")]
    let color = format!(
        "hsl({} 68% 62%)",
        Number::new(cluster_hue(Number::new(id as f64)))
    );
    rsx! {
        Tooltip {
            label: if is_on { t!("Hide {label}", label = &label) } else { t!("Show {label}", label = &label) },
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| ontoggle.call(()),
                    role: "switch",
                    "aria-checked": if is_on { "true" } else { "false" },
                    class: if is_on { "flex w-full items-center gap-2 rounded px-1.5 py-1 text-left transition-colors cursor-pointer hover:bg-surface-hover " } else { "flex w-full items-center gap-2 rounded px-1.5 py-1 text-left transition-colors cursor-pointer hover:bg-surface-hover opacity-45" },
                    "data-testid": "knowledge-graph-region-row",
                    "data-region-on": if is_on { "true" } else { "false" },
                    ..tip,
                    span {
                        class: "h-2.5 w-2.5 flex-shrink-0 rounded-full border",
                        style: if is_on { "background-color:{color};border-color:{color}" } else { "background-color:transparent;border-color:{color}" },
                        "aria-hidden": "true",
                    }
                    span { class: "min-w-0 flex-1 truncate text-[11px] text-fg", {label.clone()} }
                    span { class: "flex-shrink-0 text-[11px] tabular-nums text-fg-faint", "{count}" }
                }
            },
        }
    }
}

/// The card of a long list. It is the one that gives way: its list scrolls, and the last card stays in view.
const REGIONS_FLEX_CARD_CLASS: &str = "flex min-h-[15rem] flex-col rounded-lg border border-edge bg-surface-raised/80 backdrop-blur-md shadow-xl";

#[component]
fn FilterCard(
    facets: KnowledgeGraphFacets,
    onfacetschange: EventHandler<KnowledgeGraphFacets>,
    facet_availability: FacetAvailability,
    projects_picker: Option<Element>,
) -> Element {
    let mut collapsed = use_signal(|| false);
    let since_options = KnowledgeGraphTimeWindow::ALL.map(|window| {
        let full_name = window.full_name().show();
        let is_off = window != KnowledgeGraphTimeWindow::Any && !facet_availability.since;
        SegmentedControlOption {
            aria_label: Some(full_name.clone()),
            tip: Some(full_name),
            test_id: Some(window.test_id().to_owned()),
            disabled: is_off,
            disabled_reason: is_off.then(|| {
                t!(
                    "Nothing on this map is older than {days} days",
                    days = NARROWEST_WINDOW_DAYS
                )
            }),
            ..SegmentedControlOption::new(window, window.label().show())
        }
    });
    let any_status = SegmentedControlOption {
        aria_label: Some(t!("Any status")),
        test_id: Some("knowledge-graph-filter-outcome-any".to_owned()),
        ..SegmentedControlOption::new(None, t!("Any"))
    };
    let status_option = |outcome: KnowledgeGraphNodeOutcome| {
        let is_selectable = facet_availability.outcomes.contains(&outcome);
        let is_present = facet_availability.present_outcomes.contains(&outcome);
        let label = task_outcome_label(outcome).show();
        let disabled_reason = match (outcome, is_present, is_selectable) {
            (_, true, true) => None,
            (KnowledgeGraphNodeOutcome::Done, false, _) => Some(t!("No done tasks on this map")),
            (KnowledgeGraphNodeOutcome::Done, true, false) => {
                Some(t!("Every task on this map is done"))
            }
            (KnowledgeGraphNodeOutcome::Active, false, _) => Some(t!("No open tasks on this map")),
            (KnowledgeGraphNodeOutcome::Active, true, false) => {
                Some(t!("Every task on this map is open"))
            }
        };
        SegmentedControlOption {
            aria_label: Some(label.clone()),
            disabled_reason,
            disabled: !is_selectable,
            test_id: Some(format!("knowledge-graph-filter-outcome-{outcome}")),
            ..SegmentedControlOption::new(Some(outcome), label)
        }
    };
    let status_options: Vec<_> = std::iter::once(any_status)
        .chain(OUTCOME_ORDER.map(status_option))
        .collect();
    let (since, outcome) = (facets.since, facets.outcome);
    let known = facets.clone();
    rsx! {
        div { class: CARD_CLASS, "data-testid": "knowledge-graph-filter-card",
            SectionHeader {
                icon: rsx! {
                    Icon { icon: FUNNEL, size: 13.0, "aria-hidden": "true" }
                },
                label: t!("Filter"),
                collapsed: collapsed(),
                ontoggle: move |()| collapsed.toggle(),
                test_id: "knowledge-graph-filter-toggle",
            }
            if !collapsed() {
                div { class: "space-y-3 px-3 pb-3",
                    if let Some(picker) = projects_picker {
                        div {
                            GroupLabel {
                                label: t!("Projects"),
                                hint: t!("Which projects the map shows and a question is asked across. Starts on the open project."),
                            }
                            {picker}
                        }
                    }
                    div { class: "space-y-1.5",
                        SegmentedControl {
                            options: since_options.to_vec(),
                            value: since,
                            onchange: move |since| {
                                onfacetschange.call(KnowledgeGraphFacets { since, ..known.clone() });
                            },
                            aria_label: t!("Filter by when the conversation was last active"),
                            test_id: "knowledge-graph-filter-since",
                            quiet: true,
                            tight: true,
                            full_width: true,
                        }
                        SegmentedControl {
                            options: status_options,
                            value: outcome,
                            onchange: move |outcome| {
                                onfacetschange.call(KnowledgeGraphFacets { outcome, ..facets.clone() });
                            },
                            aria_label: t!("Filter by the task's status"),
                            test_id: "knowledge-graph-filter-outcome",
                            quiet: true,
                            tight: true,
                            full_width: true,
                        }
                    }
                }
            }
        }
    }
}

/// How many regions show, a button for all and one for none, and the filter of a long list.
#[component]
fn RegionTools(
    regions: Vec<RegionEntry>,
    facets: KnowledgeGraphFacets,
    onfacetschange: EventHandler<KnowledgeGraphFacets>,
    query: Signal<String>,
) -> Element {
    let mut query = query;
    let is_shown = |region: &&RegionEntry| !facets.hidden_regions.contains(&region.id);
    let shown_count = regions.iter().filter(is_shown).count();
    let region_count = regions.len();
    let every_id: BTreeSet<usize> = regions.iter().map(|region| region.id).collect();
    let is_none_hidden = facets.hidden_regions.is_empty();
    let known = facets.clone();
    let hide = move |hidden_regions: BTreeSet<usize>| {
        onfacetschange.call(KnowledgeGraphFacets {
            hidden_regions,
            ..known.clone()
        });
    };
    let show_all = {
        let hide = hide.clone();
        move |_| hide(BTreeSet::new())
    };
    rsx! {
        div { class: "mb-1.5 flex shrink-0 items-center justify-between",
            span { class: "text-[11px] text-fg-muted",
                {
                    t!(
                        "{shownRegionCount} of {regionCount} shown", shownRegionCount = shown_count,
                        regionCount = region_count
                    )
                }
            }
            div { class: "flex items-center gap-1",
                button {
                    r#type: "button",
                    onclick: show_all,
                    disabled: is_none_hidden,
                    class: "rounded px-1.5 py-0.5 text-[11px] text-fg-muted hover:bg-surface-hover hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent cursor-pointer disabled:cursor-default",
                    "data-testid": "knowledge-graph-regions-all",
                    {t!("All")}
                }
                button {
                    r#type: "button",
                    onclick: move |_| hide(every_id.clone()),
                    disabled: shown_count == 0,
                    class: "rounded px-1.5 py-0.5 text-[11px] text-fg-muted hover:bg-surface-hover hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent cursor-pointer disabled:cursor-default",
                    "data-testid": "knowledge-graph-regions-none",
                    {t!("None")}
                }
            }
        }
        if region_count >= REGION_FILTER_MIN {
            div { class: "relative mb-1.5 shrink-0",
                Icon {
                    icon: SEARCH,
                    size: 12.0,
                    class: "pointer-events-none absolute left-2 top-1/2 -translate-y-1/2 text-fg-muted",
                    "aria-hidden": "true",
                }
                input {
                    value: query(),
                    oninput: move |event| query.set(event.value()),
                    placeholder: t!("Find a region"),
                    "aria-label": t!("Find a region"),
                    "data-testid": "knowledge-graph-region-filter",
                    class: "w-full rounded border border-edge/60 bg-surface-control/60 py-1 pl-7 pr-6 text-[11px] text-fg placeholder:text-fg-muted outline-none focus:border-edge-input",
                }
                if !query.read().is_empty() {
                    button {
                        r#type: "button",
                        onclick: move |_| query.set(String::new()),
                        class: "absolute right-1 top-1/2 -translate-y-1/2 rounded p-0.5 text-fg-muted hover:bg-surface-hover hover:text-fg cursor-pointer",
                        "aria-label": t!("Clear region filter"),
                        "data-testid": "knowledge-graph-region-filter-clear",
                        Icon { icon: X, size: 12.0 }
                    }
                }
            }
        }
    }
}

#[component]
fn RegionList(
    regions: Vec<RegionEntry>,
    facets: KnowledgeGraphFacets,
    onfacetschange: EventHandler<KnowledgeGraphFacets>,
    query: Signal<String>,
) -> Element {
    let groups = region_groups(listed_regions(&regions, &query.read()));
    let is_grouped = groups.len() > 1 && groups.iter().any(|(name, _)| name.is_some());
    rsx! {
        div {
            class: "min-h-0 flex-1 space-y-0.5 overflow-y-auto pr-0.5",
            "data-testid": "knowledge-graph-region-list",
            if groups.is_empty() {
                p {
                    class: "px-1.5 py-2 text-[11px] text-fg-muted",
                    "data-testid": "knowledge-graph-region-filter-empty",
                    {t!("No region matches that.")}
                }
            }
            for (index, (name, members)) in groups.into_iter().enumerate() {
                div { key: "{index}:{name.as_deref().unwrap_or(\"regions\")}",
                    if let Some(name) = name.filter(|name| is_grouped && !name.is_empty()) {
                        div {
                            class: "px-1.5 pb-0.5 pt-2 text-[11px] font-semibold uppercase tracking-wide text-fg-muted",
                            "data-testid": "knowledge-graph-region-group",
                            {name}
                        }
                    }
                    for region in members {
                        RegionRow {
                            key: "{region.id}",
                            is_on: !facets.hidden_regions.contains(&region.id),
                            ontoggle: {
                                let (facets, id) = (facets.clone(), region.id);
                                move |()| {
                                    let mut facets = facets.clone();
                                    if !facets.hidden_regions.remove(&id) {
                                        facets.hidden_regions.insert(id);
                                    }
                                    onfacetschange.call(facets);
                                }
                            },
                            region,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn RegionsCard(
    regions: Vec<RegionEntry>,
    facets: KnowledgeGraphFacets,
    onfacetschange: EventHandler<KnowledgeGraphFacets>,
    granularity: KnowledgeGraphGranularity,
    available_granularities: Vec<KnowledgeGraphGranularity>,
    ongranularitychange: EventHandler<KnowledgeGraphGranularity>,
    query: Signal<String>,
    collapsed: Signal<bool>,
) -> Element {
    let mut collapsed = collapsed;
    let has_list = regions.len() > 1;
    let has_detail = available_granularities.len() > 1;
    let is_long = has_list && regions.len() >= REGION_FILTER_MIN;
    let detail_options = available_granularities.into_iter().map(|granularity| {
        let (label, tip) = granularity_texts(granularity);
        SegmentedControlOption {
            value: granularity,
            label: label.show(),
            aria_label: None,
            icon: None,
            trailing: None,
            test_id: None,
            tip: Some(tip.show()),
            disabled: false,
            disabled_reason: None,
        }
    });
    rsx! {
        div {
            class: if is_long && !collapsed() { REGIONS_FLEX_CARD_CLASS } else { CARD_CLASS },
            "data-testid": "knowledge-graph-regions-card",
            SectionHeader {
                icon: rsx! {
                    Icon { icon: LAND_PLOT, size: 13.0, "aria-hidden": "true" }
                },
                label: t!("Regions"),
                collapsed: collapsed(),
                ontoggle: move |()| collapsed.toggle(),
                test_id: "knowledge-graph-regions-toggle",
            }
            if !collapsed() {
                div { class: "flex min-h-0 flex-1 flex-col px-3 pb-3",
                    if has_detail {
                        div { class: if has_list { "shrink-0 mb-3" } else { "shrink-0 " },
                            GroupLabel {
                                label: t!("Detail"),
                                hint: t!("How finely the map is cut into regions. Each one is computed with the map, so switching is instant. No measurement can pick this for you: every way of scoring a clustering prefers the fewest regions on a cloud this continuous, so it is a question of how much detail you want to read."),
                            }
                            SegmentedControl {
                                options: detail_options.collect::<Vec<_>>(),
                                value: granularity,
                                onchange: ongranularitychange,
                                aria_label: t!("Region detail"),
                                test_id: "knowledge-graph-granularity",
                                full_width: true,
                            }
                        }
                    }
                    if has_list {
                        RegionTools {
                            regions: regions.clone(),
                            facets: facets.clone(),
                            onfacetschange,
                            query,
                        }
                        RegionList {
                            regions,
                            facets,
                            onfacetschange,
                            query,
                        }
                    }
                }
            }
        }
    }
}

/// Something of the map that shows or hides.
#[component]
fn ShowSwitch(
    name: String,
    is_shown: bool,
    onchange: EventHandler<bool>,
    aria_label: String,
    test_id: &'static str,
) -> Element {
    rsx! {
        SegmentedControl {
            options: vec![
                SegmentedControlOption::new(true, name),
                SegmentedControlOption::new(false, t!("Hidden")),
            ],
            value: is_shown,
            onchange,
            aria_label,
            test_id,
            full_width: true,
        }
    }
}

#[derive(Clone, PartialEq, Props)]
pub struct DisplayProps {
    pub color_mode: KnowledgeGraphColorMode,
    pub oncolormodechange: EventHandler<KnowledgeGraphColorMode>,
    /// The ones that say something about this map.
    pub available_color_modes: Vec<KnowledgeGraphColorMode>,
    pub show_labels: bool,
    pub onshowlabelschange: EventHandler<bool>,
    pub show_titles: bool,
    pub onshowtitleschange: EventHandler<bool>,
    pub show_edges: bool,
    pub onshowedgeschange: EventHandler<bool>,
}

#[component]
fn DisplayCard(display: DisplayProps) -> Element {
    let mut collapsed = use_signal(|| false);
    let DisplayProps {
        color_mode,
        oncolormodechange,
        available_color_modes,
        show_labels,
        onshowlabelschange,
        show_titles,
        onshowtitleschange,
        show_edges,
        onshowedgeschange,
    } = display;
    let shown = COLOR_OPTIONS.iter().find(|(mode, ..)| *mode == color_mode);
    let options = COLOR_OPTIONS
        .iter()
        .filter(|(mode, ..)| available_color_modes.contains(mode))
        .map(|(_, value, label, _)| SelectOption::new(*value, label.show()));
    let pick = move |picked: String| {
        if let Some((mode, ..)) = COLOR_OPTIONS.iter().find(|(_, value, ..)| *value == picked) {
            oncolormodechange.call(*mode);
        }
    };
    rsx! {
        div { class: CARD_CLASS,
            SectionHeader {
                icon: rsx! {
                    Icon { icon: SLIDERS_HORIZONTAL, size: 13.0, "aria-hidden": "true" }
                },
                label: t!("Display"),
                collapsed: collapsed(),
                ontoggle: move |()| collapsed.toggle(),
                test_id: "knowledge-graph-controls-toggle",
            }
            if !collapsed() {
                div { class: "space-y-3 px-3 pb-3",
                    div {
                        GroupLabel {
                            label: t!("Color by"),
                            hint: shown.map(|(.., hint)| hint.show()),
                        }
                        Select {
                            value: shown.map(|(_, value, ..)| *value).unwrap_or_default(),
                            options: options.collect::<Vec<_>>(),
                            onchange: pick,
                            "aria-label": t!("Color conversations by"),
                            "data-testid": "knowledge-graph-color-mode",
                        }
                    }
                    div {
                        GroupLabel { label: t!("Show") }
                        div { class: "space-y-1.5",
                            ShowSwitch {
                                name: t!("Regions"),
                                is_shown: show_labels,
                                onchange: onshowlabelschange,
                                aria_label: t!("Region labels"),
                                test_id: "knowledge-graph-toggle-labels",
                            }
                            ShowSwitch {
                                name: t!("Titles"),
                                is_shown: show_titles,
                                onchange: onshowtitleschange,
                                aria_label: t!("Conversation titles"),
                                test_id: "knowledge-graph-toggle-titles",
                            }
                            ShowSwitch {
                                name: t!("Links"),
                                is_shown: show_edges,
                                onchange: onshowedgeschange,
                                aria_label: t!("Similarity links"),
                                test_id: "knowledge-graph-toggle-edges",
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn KnowledgeGraphControls(
    display: DisplayProps,
    facets: KnowledgeGraphFacets,
    onfacetschange: EventHandler<KnowledgeGraphFacets>,
    facet_availability: FacetAvailability,
    /// In the order of the map's regions.
    regions: Vec<RegionEntry>,
    granularity: KnowledgeGraphGranularity,
    /// The ones that cut this map differently.
    available_granularities: Vec<KnowledgeGraphGranularity>,
    ongranularitychange: EventHandler<KnowledgeGraphGranularity>,
    coverage: KnowledgeGraphCoverageSummary,
    index: KnowledgeGraphIndexSummary,
    semantic_available: bool,
    edge_count: usize,
    projects_picker: Option<Element>,
    /// Not there in a window with no settings.
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    // Kept here, since the card goes while a map has one region.
    let query = use_signal(String::new);
    let regions_collapsed = use_signal(|| false);
    rsx! {
        div {
            class: "pointer-events-auto flex max-h-full w-64 flex-col gap-3 overflow-y-auto",
            "data-testid": "knowledge-graph-controls",
            FilterCard {
                facets: facets.clone(),
                onfacetschange,
                facet_availability,
                projects_picker,
            }
            if regions.len() > 1 || available_granularities.len() > 1 {
                RegionsCard {
                    regions,
                    facets,
                    onfacetschange,
                    granularity,
                    available_granularities,
                    ongranularitychange,
                    query,
                    collapsed: regions_collapsed,
                }
            }
            DisplayCard { display }
            KnowledgeGraphIndexCard {
                index,
                coverage,
                semantic_available,
                edge_count,
                onopensettings,
            }
        }
    }
}

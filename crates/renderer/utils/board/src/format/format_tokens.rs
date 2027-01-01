//! Token counts, context sizes and model names as the screens show them.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::{ModelDisplayGroup, parse_model_id};
pub use kangentic_shared_domain::sessions::{is_context_occupancy_known, is_context_window_known};
use kangentic_shared_types::{ModelAliasOption, Number};
use serde::Serialize;

use crate::js;

/// The units of a token count, largest first.
const TOKEN_UNITS: [(f64, &str); 4] = [
    (1_000_000_000_000.0, "T"),
    (1_000_000_000.0, "B"),
    (1_000_000.0, "M"),
    (1000.0, "k"),
];

/// Model names from the agent, by model id.
pub type DisplayNames = IndexMap<String, String>;

/// One decimal, without a last `.0`.
fn short_decimal(value: f64) -> String {
    let text = js::to_fixed_1(value);
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}

/// A token count in short: 850 is `850`, 1200 is `1.2k`, 1200000 is `1.2M`. What rounds up to 1000 of a unit
/// is one of the next, so 999960 is `1M`. `NaN` is `NaNT`, as in the original.
#[must_use]
pub fn format_token_count(count: f64) -> String {
    let Some(place) = TOKEN_UNITS
        .iter()
        .position(|(size, _)| count >= *size || count.is_nan())
    else {
        return Number::new(count).to_string();
    };
    let scaled = |(size, suffix): (f64, &str)| format!("{}{suffix}", short_decimal(count / size));
    let unit = TOKEN_UNITS[place];
    let larger = place.checked_sub(1).map(|larger| TOKEN_UNITS[larger]);
    // 999.95 is the least that `toFixed(1)` makes 1000.0 of.
    let rounds_up = js::to_fixed_1(count / unit.0) == "1000.0";
    scaled(larger.filter(|_| rounds_up).unwrap_or(unit))
}

/// A context size as a badge: `200K`, `1M`. `None` for a size nobody knows.
#[must_use]
pub fn format_context_window(tokens: f64) -> Option<String> {
    if !tokens.is_finite() || tokens <= 0.0 {
        return None;
    }
    let (value, suffix) = if tokens < 1_000_000.0 {
        (tokens / 1000.0, "K")
    } else {
        (tokens / 1_000_000.0, "M")
    };
    // `0.04K` reads `0.0K`, as in the original.
    let text = if value.fract() == 0.0 {
        Number::new(value).to_string()
    } else {
        js::to_fixed_1(value)
    };
    Some(format!("{text}{suffix}"))
}

/// The context size badge of a model's row. A row with a 1M choice beside it has none, because the choice
/// says so. `context_windows` holds what sessions reported, by base model id.
#[must_use]
pub fn model_context_badge_label(
    group: &ModelDisplayGroup,
    context_windows: &IndexMap<String, Number>,
) -> Option<String> {
    if group.primary_is_one_million {
        return Some("1M".to_owned());
    }
    if group.one_million_id.is_some() {
        return None;
    }
    let window = context_windows.get(&parse_model_id(&group.primary_id).base_id)?;
    format_context_window(window.get())
}

/// A model's name: the agent's own, or else the id. An id with a date in it gets the date behind the name,
/// since the agent names it like the one without.
#[must_use]
pub fn model_row_label(id: &str, display_names: &DisplayNames) -> String {
    let Some(name) = display_names.get(id).filter(|name| !name.is_empty()) else {
        return id.to_owned();
    };
    match parse_model_id(id)
        .dated_snapshot
        .filter(|date| !date.is_empty())
    {
        None => name.clone(),
        Some(date) => {
            let part = |start, end| js::slice(&date, start, end);
            format!("{name} \u{b7} {}-{}-{}", part(0, 4), part(4, 6), part(6, 8))
        }
    }
}

/// What the row of a floating name, such as `opus`, shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AliasRowView {
    pub label: String,
    /// The model it runs today. `None` when the agent did not say.
    pub target: Option<String>,
    /// The hover text.
    pub title: String,
}

#[must_use]
pub fn alias_row_view(
    alias: &ModelAliasOption,
    aliases: &[ModelAliasOption],
    display_names: &DisplayNames,
) -> AliasRowView {
    AliasRowView {
        label: model_row_label(&alias.id, display_names),
        target: alias
            .resolves_to
            .as_deref()
            .map(|model| model_row_label(model, display_names)),
        title: model_alias_title(&alias.id, aliases, display_names)
            .unwrap_or_else(|| alias.id.clone()),
    }
}

/// The heading over the floating names in a model picker.
#[must_use]
pub fn model_alias_group_heading() -> String {
    t!("Latest")
}

/// The heading of the picker's folded part. Under floating names it holds every version, and without them
/// only the older ones.
#[must_use]
pub fn model_version_section_label(has_aliases: bool) -> String {
    if has_aliases {
        t!("Specific versions")
    } else {
        t!("Older versions")
    }
}

/// The offered ids by the agent's name for them, in lowercase, to find the one a user typed the name of. Of
/// ids with one name the shortest counts, which is the one without a date.
#[must_use]
pub fn build_offered_ids_by_display_name(
    offered_ids: &[String],
    display_names: &DisplayNames,
) -> HashMap<String, String> {
    let mut ids_by_name: HashMap<String, String> = HashMap::new();
    for id in offered_ids {
        let Some(name) = display_names.get(id).filter(|name| !name.is_empty()) else {
            continue;
        };
        let current = ids_by_name.entry(js::trim(name).to_lowercase());
        let current = current.or_insert_with(|| id.clone());
        if js::length(id) < js::length(current) {
            current.clone_from(id);
        }
    }
    ids_by_name
}

/// The hover text of a floating name, which says what it runs today. `None` when `id` is no floating name.
#[must_use]
pub fn model_alias_title(
    id: &str,
    aliases: &[ModelAliasOption],
    display_names: &DisplayNames,
) -> Option<String> {
    let alias = aliases.iter().find(|candidate| candidate.id == id)?;
    let model_family = model_row_label(&alias.id, display_names);
    let resolves_to = alias
        .resolves_to
        .as_deref()
        .filter(|model| !model.is_empty());
    Some(match resolves_to {
        None => t!("Latest {modelFamily}", modelFamily = model_family),
        Some(model) => t!(
            "Latest {modelFamily}, currently {currentModel}",
            modelFamily = model_family,
            currentModel = model_row_label(model, display_names)
        ),
    })
}

/// Whether more tokens are in use than the known window holds, which happens around an automatic compaction.
#[must_use]
pub fn is_context_window_over_budget(context_window_size: f64, used_tokens: f64) -> bool {
    context_window_size > 0.0 && used_tokens > context_window_size
}

/// The part of the context window in use, as the percentage to show: 0 when nobody knows, 100 when it is over.
#[must_use]
pub fn context_window_display_percent(
    context_window_size: f64,
    used_tokens: f64,
    used_percentage: f64,
) -> f64 {
    let rounded = || js::min(100.0, js::round(used_percentage));
    if !is_context_window_known(context_window_size) {
        if is_context_occupancy_known(context_window_size, used_tokens, used_percentage) {
            rounded()
        } else {
            0.0
        }
    } else if is_context_window_over_budget(context_window_size, used_tokens) {
        100.0
    } else {
        rounded()
    }
}

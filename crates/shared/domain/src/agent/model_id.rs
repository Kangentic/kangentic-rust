//! Reads, names, groups and orders model ids.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::compare_text;
use kangentic_shared_types::{ModelAliasOption, Number};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::js;

const ONE_MILLION_SUFFIX: &str = "[1m]";

/// A model id taken apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedModelId {
    pub id: String,
    /// The id without its date and its `[1m]`.
    pub base_id: String,
    pub is_one_million_variant: bool,
    /// The date at the end, as `20251001`.
    pub dated_snapshot: Option<String>,
}

#[must_use]
pub fn parse_model_id(id: &str) -> ParsedModelId {
    let without_suffix = id.strip_suffix(ONE_MILLION_SUFFIX);
    let remainder = without_suffix.unwrap_or(id);
    let dated = split_date(remainder);
    ParsedModelId {
        id: id.to_owned(),
        base_id: dated.map_or(remainder, |(base, _)| base).to_owned(),
        is_one_million_variant: without_suffix.is_some(),
        dated_snapshot: dated.map(|(_, date)| date.to_owned()),
    }
}

/// Splits `-20251001` off the end, when it can be a date.
fn split_date(text: &str) -> Option<(&str, &str)> {
    let (base, date) = text.rsplit_once('-')?;
    let in_range = |range: std::ops::Range<usize>, highest: u8| {
        date.get(range)
            .and_then(|part| part.parse::<u8>().ok())
            .is_some_and(|part| (1..=highest).contains(&part))
    };
    let is_date = date.len() == 8
        && js::is_digits(date)
        && date.starts_with("20")
        && in_range(4..6, 12)
        && in_range(6..8, 31);
    is_date.then_some((base, date))
}

/// A name for a model from its id alone: `claude-opus-4-8[1m]` is `Opus 4.8 (1M)`.
#[must_use]
pub fn humanize_model_id(model_id: &str) -> Option<String> {
    static BRACKETED: LazyLock<Regex> = LazyLock::new(|| js::pattern(r"\[([^\]]+)\]"));
    static BRACKETS: LazyLock<Regex> = LazyLock::new(|| js::pattern(r"\[[^\]]*\]"));

    let trimmed = js::trim(model_id);
    let bracketed = BRACKETED
        .captures(trimmed)
        .and_then(|found| found.get(1))
        .map(|text| text.as_str());
    let base = BRACKETS.replace(trimmed, "");
    let without_vendor = match base.split_at_checked("claude-".len()) {
        Some((vendor, rest)) if vendor.eq_ignore_ascii_case("claude-") => rest,
        _ => &base,
    };

    let mut names = Vec::new();
    let mut versions = Vec::new();
    for segment in without_vendor
        .split('-')
        .filter(|segment| !segment.is_empty())
    {
        if !js::is_digits(segment) {
            names.push(js::capitalize(segment));
        } else if segment.len() < 6 {
            versions.push(segment);
        }
    }
    let label = [names.join(" "), versions.join(".")]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if label.is_empty() {
        return None;
    }
    Some(match bracketed {
        Some(text) => format!("{label} ({})", text.to_uppercase()),
        None => label,
    })
}

/// A model's name without a context size such as `(1M context)`, or a name made from its id.
#[must_use]
pub fn base_model_label(display_name: Option<&str>, base_id: &str) -> String {
    static CONTEXT_WINDOW_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        let space = js::SPACE;
        js::pattern(&format!(
            r"{space}*\({space}*[0-9]+(?:\.[0-9]+)?{space}*[KkMm](?-u:\b)[^)]*\){space}*$"
        ))
    });

    let stripped = display_name.map(|name| CONTEXT_WINDOW_SUFFIX.replace(name, ""));
    match stripped.as_deref().map(js::trim) {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => humanize_model_id(base_id).unwrap_or_else(|| base_id.to_owned()),
    }
}

/// The id a written name stands for: `Opus 4.8 (1M)` is `claude-opus-4-8[1m]`, and `Opus` is `opus`.
#[must_use]
pub fn resolve_model_selector(input: &str) -> String {
    static FRIENDLY_NAME: LazyLock<Regex> = LazyLock::new(|| {
        let space = js::SPACE;
        js::pattern(&format!(
            r"^([A-Za-z][a-z]+)(?:{space}+([0-9]+(?:\.[0-9]+)*))?({space}*\(1[Mm]\))?$"
        ))
    });

    let trimmed = js::trim(input);
    let Some(found) = FRIENDLY_NAME.captures(trimmed) else {
        return trimmed.to_owned();
    };
    let family = found[1].to_ascii_lowercase();
    let id = match found.get(2) {
        Some(version) => format!("claude-{family}-{}", version.as_str().replace('.', "-")),
        None => family,
    };
    if found.get(3).is_some() {
        id + ONE_MILLION_SUFFIX
    } else {
        id
    }
}

/// [`resolve_model_selector`] for a name with a space in it. Anything else is an id already.
#[must_use]
pub fn resolve_spaced_model_name(input: &str) -> String {
    let written = js::trim(input);
    if has_model_id_shape(written) {
        written.to_owned()
    } else {
        resolve_model_selector(written)
    }
}

/// Whether the text can be an id, which has no space.
#[must_use]
pub fn has_model_id_shape(value: &str) -> bool {
    !value.contains(js::is_space)
}

#[must_use]
pub fn resolve_effort_selector(input: &str) -> String {
    js::trim(input).to_lowercase()
}

/// A model id's family and the numbers at its end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedModelFamily {
    pub family: String,
    pub version: Vec<Number>,
}

#[must_use]
pub fn parse_model_family(base_id: &str) -> ParsedModelFamily {
    let segments: Vec<&str> = base_id.split('-').collect();
    let numbers = segments
        .iter()
        .rev()
        .take_while(|segment| js::is_digits(segment))
        .count();
    let (family, version) = segments.split_at(segments.len() - numbers);
    ParsedModelFamily {
        family: family.join("-"),
        version: version
            .iter()
            .map(|part| Number::new(part.parse().unwrap_or(f64::NAN)))
            .collect(),
    }
}

/// Orders versions part by part. A missing part comes before `0`, so `4` is before `4.0`.
#[must_use]
pub fn compare_model_version(first: &[Number], second: &[Number]) -> Ordering {
    let part =
        |version: &[Number], index: usize| version.get(index).map_or(-1.0, |part| part.get());
    (0..first.len().max(second.len()))
        .map(|index| part(first, index).total_cmp(&part(second, index)))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// One model in the picker, with its other forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDisplayGroup {
    pub primary_id: String,
    /// The `[1m]` form, when it is not the primary one.
    pub one_million_id: Option<String>,
    pub primary_is_one_million: bool,
    /// Dated builds, newest first.
    pub pinned_build_ids: Vec<String>,
    /// A newer version of the same family is in the list.
    pub is_superseded: bool,
}

/// Puts the forms of one model together, and marks the ones a newer version replaced.
#[must_use]
pub fn group_model_ids<Id: AsRef<str>>(ids: &[Id]) -> Vec<ModelDisplayGroup> {
    let mut members_by_base: IndexMap<String, Vec<ParsedModelId>> = IndexMap::new();
    for id in ids {
        let parsed = parse_model_id(id.as_ref());
        let members = members_by_base.entry(parsed.base_id.clone()).or_default();
        if !members.iter().any(|member| member.id == parsed.id) {
            members.push(parsed);
        }
    }

    let mut groups: Vec<(ParsedModelFamily, ModelDisplayGroup)> = members_by_base
        .iter()
        .filter_map(|(base_id, members)| Some((parse_model_family(base_id), group_of(members)?)))
        .collect();

    let mut newest_by_family: IndexMap<String, Vec<Number>> = IndexMap::new();
    for (parsed, _) in groups
        .iter()
        .filter(|(parsed, _)| !parsed.version.is_empty())
    {
        let newest = newest_by_family
            .entry(parsed.family.clone())
            .or_insert_with(|| parsed.version.clone());
        if compare_model_version(&parsed.version, newest).is_gt() {
            newest.clone_from(&parsed.version);
        }
    }
    for (parsed, group) in &mut groups {
        group.is_superseded = !parsed.version.is_empty()
            && newest_by_family
                .get(&parsed.family)
                .is_some_and(|newest| compare_model_version(&parsed.version, newest).is_lt());
    }

    let mut groups: Vec<ModelDisplayGroup> = groups.into_iter().map(|(_, group)| group).collect();
    groups.sort_by(|first, second| compare_text(&first.primary_id, &second.primary_id));
    groups
}

/// The group for the forms of one model, all with the same base id.
fn group_of(members: &[ParsedModelId]) -> Option<ModelDisplayGroup> {
    let undated = |one_million: bool| {
        members.iter().find(|member| {
            member.is_one_million_variant == one_million && member.dated_snapshot.is_none()
        })
    };
    let plain_one_million = undated(true);
    let mut dated: Vec<&ParsedModelId> = members
        .iter()
        .filter(|member| member.dated_snapshot.is_some())
        .collect();
    dated.sort_by(|first, second| {
        // Both are eight digits, so their text orders as `localeCompare` does.
        second
            .dated_snapshot
            .cmp(&first.dated_snapshot)
            .then_with(|| compare_text(&first.id, &second.id))
    });
    let primary = undated(false)
        .or_else(|| {
            dated
                .iter()
                .copied()
                .find(|member| !member.is_one_million_variant)
        })
        .or(plain_one_million)
        .or_else(|| dated.first().copied())?;
    Some(ModelDisplayGroup {
        primary_id: primary.id.clone(),
        one_million_id: plain_one_million
            .filter(|member| member.id != primary.id)
            .map(|member| member.id.clone()),
        primary_is_one_million: primary.is_one_million_variant,
        pinned_build_ids: dated
            .iter()
            .filter(|member| member.id != primary.id)
            .map(|member| member.id.clone())
            .collect(),
        is_superseded: false,
    })
}

/// A row under the picker's "All versions".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum ModelVersionRow {
    Group {
        group: ModelDisplayGroup,
        sort_id: String,
    },
    /// One dated build.
    Pin { id: String, sort_id: String },
}

impl ModelVersionRow {
    fn sort_id(&self) -> &str {
        match self {
            Self::Group { sort_id, .. } | Self::Pin { sort_id, .. } => sort_id,
        }
    }
}

/// What the model picker shows, in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPickerRows {
    /// Selectors that follow a family's latest release.
    pub alias_rows: Vec<ModelAliasOption>,
    pub top_groups: Vec<ModelDisplayGroup>,
    pub version_rows: Vec<ModelVersionRow>,
    /// Every id a version row can select.
    pub version_selectable_ids: IndexSet<String>,
}

fn compare_version_rows(first: &ModelVersionRow, second: &ModelVersionRow) -> Ordering {
    let first_family = family_of(first.sort_id());
    let second_family = family_of(second.sort_id());
    compare_text(&first_family.family, &second_family.family)
        .then_with(|| compare_model_version(&second_family.version, &first_family.version))
        .then_with(|| compare_text(first.sort_id(), second.sort_id()))
}

fn family_of(id: &str) -> ParsedModelFamily {
    parse_model_family(&parse_model_id(id).base_id)
}

/// Splits the ids into the picker's rows: aliases, the newest models, and all versions.
#[must_use]
pub fn plan_model_picker_rows<Id: AsRef<str>>(
    ids: &[Id],
    aliases: &[ModelAliasOption],
) -> ModelPickerRows {
    let alias_ids: HashSet<&str> = aliases.iter().map(|alias| alias.id.as_str()).collect();
    let resolved = aliases
        .iter()
        .filter_map(|alias| alias.resolves_to.as_deref())
        .filter(|id| !id.is_empty());
    let covered: HashSet<String> = alias_ids
        .iter()
        .copied()
        .chain(resolved)
        .map(|id| parse_model_id(id).base_id)
        .collect();

    let own_ids: Vec<&str> = ids
        .iter()
        .map(AsRef::as_ref)
        .filter(|id| !alias_ids.contains(id))
        .collect();
    let groups = group_model_ids(&own_ids);
    let pinned: Vec<String> = groups
        .iter()
        .flat_map(|group| group.pinned_build_ids.iter().cloned())
        .collect();
    let (demoted, top_groups): (Vec<_>, Vec<_>) = groups.into_iter().partition(|group| {
        group.is_superseded || covered.contains(&parse_model_id(&group.primary_id).base_id)
    });

    let mut version_selectable_ids = IndexSet::new();
    for group in &demoted {
        version_selectable_ids.insert(group.primary_id.clone());
        version_selectable_ids.extend(group.one_million_id.clone());
    }
    version_selectable_ids.extend(pinned.iter().cloned());

    let mut version_rows: Vec<ModelVersionRow> = demoted
        .into_iter()
        .map(|group| ModelVersionRow::Group {
            sort_id: group.primary_id.clone(),
            group,
        })
        .chain(pinned.into_iter().map(|id| ModelVersionRow::Pin {
            sort_id: id.clone(),
            id,
        }))
        .collect();
    version_rows.sort_by(compare_version_rows);
    ModelPickerRows {
        alias_rows: aliases.to_vec(),
        top_groups,
        version_rows,
        version_selectable_ids,
    }
}

/// The newest model of the same family, when it is newer than `value`.
#[must_use]
pub fn newer_model_for<Id: AsRef<str>>(value: &str, ids: &[Id]) -> Option<String> {
    let current = family_of(value);
    if current.version.is_empty() {
        return None;
    }
    let family_ids: Vec<&str> = ids
        .iter()
        .map(AsRef::as_ref)
        .filter(|id| family_of(id).family == current.family)
        .collect();
    let mut newest: Option<(String, Vec<Number>)> = None;
    for group in group_model_ids(&family_ids) {
        let version = family_of(&group.primary_id).version;
        let known = newest
            .as_ref()
            .map_or(&current.version, |(_, version)| version);
        if !version.is_empty() && compare_model_version(&version, known).is_gt() {
            newest = Some((group.primary_id, version));
        }
    }
    newest.map(|(id, _)| id)
}

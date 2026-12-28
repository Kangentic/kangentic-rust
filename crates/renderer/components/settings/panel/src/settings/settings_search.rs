//! The search of the settings panel: which settings a query finds, and what the tiles ask about it.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_shared_domain::js;

use super::settings_registry::SettingDefinition;
use super::settings_tabs::SettingsTab;

/// What a query finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub matching_ids: Rc<HashSet<&'static str>>,
    pub tab_match_counts: Rc<IndexMap<SettingsTab, usize>>,
}

/// Finds the settings that hold every word of the query, in the texts as they show or in a keyword.
pub fn compute_search_results(
    query: &str,
    registry: impl IntoIterator<Item = &'static SettingDefinition>,
) -> SearchResults {
    let query = query.to_lowercase();
    let is_edge_mark = |mark: char| matches!(mark, '"' | '\'' | '.' | ',' | '!' | '?' | ';' | ':');
    let tokens: Vec<&str> = query
        .split(js::is_space)
        .map(|token| token.trim_matches(is_edge_mark))
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() {
        return SearchResults::default();
    }
    let mut matching_ids = HashSet::new();
    let mut tab_match_counts = IndexMap::new();
    for entry in registry {
        let mut fields = vec![
            entry.label.show(),
            entry.description.show(),
            entry
                .section
                .map(|section| section.show())
                .unwrap_or_default(),
            entry.tab.label().show(),
        ];
        fields.extend(entry.keywords.iter().map(|&keyword| keyword.to_owned()));
        let searchable = fields.join(" ").to_lowercase();
        if tokens.iter().all(|token| searchable.contains(token)) {
            matching_ids.insert(entry.id);
            *tab_match_counts.entry(entry.tab).or_default() += 1;
        }
    }
    SearchResults {
        matching_ids: matching_ids.into(),
        tab_match_counts: tab_match_counts.into(),
    }
}

/// The search as the tiles see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsSearch {
    pub is_searching: bool,
    pub matching_ids: Rc<HashSet<&'static str>>,
    pub query: String,
}

impl SettingsSearch {
    #[must_use]
    pub fn new(query: String, matching_ids: Rc<HashSet<&'static str>>) -> Self {
        Self {
            is_searching: !js::trim(&query).is_empty(),
            matching_ids,
            query,
        }
    }

    /// Whether a tile shows. One with no id always does.
    #[must_use]
    pub fn shows(&self, search_id: Option<&str>) -> bool {
        !self.is_searching
            || search_id.is_none_or(|id| id.is_empty() || self.matching_ids.contains(id))
    }

    /// Whether a group shows: when one of its settings does. A group with no ids always does.
    #[must_use]
    pub fn shows_any(&self, search_ids: &[&str]) -> bool {
        !self.is_searching
            || search_ids.is_empty()
            || search_ids.iter().any(|id| self.matching_ids.contains(id))
    }
}

/// Tells everything inside what is being searched.
#[component]
pub fn SettingsSearchProvider(
    query: String,
    matching_ids: Rc<HashSet<&'static str>>,
    children: Element,
) -> Element {
    let search = use_memo(use_reactive(
        (&query, &matching_ids),
        |(query, matching_ids)| SettingsSearch::new(query, matching_ids),
    ));
    use_context_provider(|| search);
    children
}

/// The search around this component, or none.
#[must_use]
pub fn use_settings_search() -> SettingsSearch {
    use_hook(try_consume_context::<Memo<SettingsSearch>>)
        .map(|search| search())
        .unwrap_or_default()
}

/// See [`SettingsSearch::shows`].
#[must_use]
pub fn use_setting_visible(search_id: Option<&str>) -> bool {
    use_settings_search().shows(search_id)
}

/// See [`SettingsSearch::shows_any`].
#[must_use]
pub fn use_any_setting_visible(search_ids: &[&str]) -> bool {
    use_settings_search().shows_any(search_ids)
}

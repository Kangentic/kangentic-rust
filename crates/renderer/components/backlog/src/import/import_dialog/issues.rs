//! What a source has to import, in which order, and which of it the filters leave.

use std::cell::OnceCell;
use std::ops::Deref;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ExternalIssue, ExternalIssueStateCategory, ExternalSource};
use kangentic_ui_hooks::format::datetime::LocalTime;

/// The state of an issue whose tracker tells none.
pub const UNKNOWN_STATE: &str = "unknown";

/// The number or key people know an issue by, or nothing.
#[must_use]
pub fn display_id(issue: &ExternalIssue) -> String {
    if let Some(id) = issue.display_id.as_ref().filter(|id| !id.is_empty()) {
        return id.clone();
    }
    if issue.external_source != ExternalSource::GithubProjects {
        return format!("#{}", issue.external_id);
    }
    // `/\/issues\/(\d+)$/`. What a project holds besides issues has no number.
    let number = issue
        .external_url
        .rsplit_once("/issues/")
        .map(|(_, number)| number);
    let number = number.filter(|number| {
        !number.is_empty() && number.bytes().all(|character| character.is_ascii_digit())
    });
    number.map_or_else(String::new, |number| format!("#{number}"))
}

/// All that the search looks in.
#[must_use]
pub fn search_haystack(issue: &ExternalIssue) -> String {
    let state = if issue.state == UNKNOWN_STATE {
        ""
    } else {
        &issue.state
    };
    let mut parts = vec![
        display_id(issue),
        issue.title.clone(),
        issue.work_item_type.clone().unwrap_or_default(),
        state.to_owned(),
    ];
    parts.extend(issue.labels.iter().cloned());
    let assignee = issue
        .assignee
        .as_ref()
        .filter(|assignee| !assignee.is_empty());
    parts.push(assignee.map_or_else(String::new, |assignee| format!("@{assignee}")));
    parts.join("\n").to_lowercase()
}

/// The newest first. One with no date that can be read is as old as can be.
#[must_use]
pub fn sort_by_created_desc(mut issues: Vec<ExternalIssue>) -> Vec<ExternalIssue> {
    let zone = LocalTime::now().zone;
    issues.sort_by_cached_key(|issue| {
        let created = js::parse_date(&issue.created_at, &zone).unwrap_or(0);
        std::cmp::Reverse(created)
    });
    issues
}

/// One issue of the list. Clones are the same one, and only those are equal.
#[derive(Debug, Clone)]
pub struct LoadedIssue(Rc<Loaded>);

#[derive(Debug)]
struct Loaded {
    id: Rc<str>,
    issue: ExternalIssue,
    haystack: OnceCell<String>,
}

impl LoadedIssue {
    #[must_use]
    pub fn id(&self) -> &Rc<str> {
        &self.0.id
    }

    fn haystack(&self) -> &str {
        self.0
            .haystack
            .get_or_init(|| search_haystack(&self.0.issue))
    }
}

impl From<ExternalIssue> for LoadedIssue {
    fn from(issue: ExternalIssue) -> Self {
        Self(Rc::new(Loaded {
            id: Rc::from(issue.external_id.as_str()),
            issue,
            haystack: OnceCell::new(),
        }))
    }
}

impl Deref for LoadedIssue {
    type Target = ExternalIssue;

    fn deref(&self) -> &ExternalIssue {
        &self.0.issue
    }
}

impl PartialEq for LoadedIssue {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFilter {
    Open,
    Closed,
    All,
}

/// Which issues show.
#[derive(Debug, Clone, PartialEq)]
pub struct IssueFilters {
    pub state: StateFilter,
    pub text: String,
    pub statuses: IndexSet<String>,
    pub assignees: IndexSet<String>,
    pub types: IndexSet<String>,
    pub labels: IndexSet<String>,
    pub hide_imported: bool,
}

impl Default for IssueFilters {
    fn default() -> Self {
        Self {
            state: StateFilter::Open,
            text: String::new(),
            statuses: IndexSet::new(),
            assignees: IndexSet::new(),
            types: IndexSet::new(),
            labels: IndexSet::new(),
            hide_imported: true,
        }
    }
}

impl IssueFilters {
    /// A `#` in front goes, so `#42` finds 42 in any tracker.
    fn search_term(&self) -> String {
        let text = js::trim(&self.text);
        text.strip_prefix('#').unwrap_or(text).to_lowercase()
    }

    /// Whether somebody filters by more than the state and what is imported.
    #[must_use]
    pub fn are_active(&self) -> bool {
        let sets = [&self.statuses, &self.assignees, &self.types, &self.labels];
        !self.search_term().is_empty() || sets.iter().any(|set| !set.is_empty())
    }

    /// Takes back all that [`IssueFilters::are_active`] tells of.
    pub fn clear(&mut self) {
        *self = Self {
            state: self.state,
            hide_imported: self.hide_imported,
            ..Self::default()
        };
    }

    #[must_use]
    pub fn leave(&self, issues: &[LoadedIssue]) -> Vec<LoadedIssue> {
        let term = self.search_term();
        let state = match self.state {
            StateFilter::Open => Some(ExternalIssueStateCategory::Open),
            StateFilter::Closed => Some(ExternalIssueStateCategory::Closed),
            StateFilter::All => None,
        };
        let has = |set: &IndexSet<String>, value: Option<&String>| {
            set.is_empty() || value.is_some_and(|value| set.contains(value))
        };
        let stays = |issue: &&LoadedIssue| {
            !(self.hide_imported && issue.already_imported)
                && state.is_none_or(|state| issue.state_category == state)
                && (term.is_empty() || issue.haystack().contains(&term))
                && has(&self.statuses, Some(&issue.state))
                && has(&self.assignees, issue.assignee.as_ref())
                && has(&self.types, issue.work_item_type.as_ref())
                && (self.labels.is_empty()
                    || issue.labels.iter().any(|label| self.labels.contains(label)))
        };
        issues.iter().filter(stays).cloned().collect()
    }
}

/// What there is to filter by.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FilterChoices {
    pub types: Vec<String>,
    pub statuses: Vec<String>,
    pub assignees: Vec<String>,
    pub labels: Vec<String>,
}

impl FilterChoices {
    #[must_use]
    pub fn of(issues: &[LoadedIssue]) -> Self {
        let filled = |text: &&String| !text.is_empty();
        Self {
            types: sorted(
                issues
                    .iter()
                    .filter_map(|issue| issue.work_item_type.as_ref())
                    .filter(filled),
            ),
            statuses: statuses(issues),
            assignees: sorted(
                issues
                    .iter()
                    .filter_map(|issue| issue.assignee.as_ref())
                    .filter(filled),
            ),
            labels: sorted(issues.iter().flat_map(|issue| &issue.labels)),
        }
    }
}

fn sorted<'a>(texts: impl Iterator<Item = &'a String>) -> Vec<String> {
    let texts: IndexSet<&String> = texts.collect();
    let mut texts: Vec<String> = texts.into_iter().cloned().collect();
    texts.sort_by(|one, other| js::compare_units(one, other));
    texts
}

/// As they stand on the tracker's board from left to right, and by name where it tells no place.
fn statuses(issues: &[LoadedIssue]) -> Vec<String> {
    let mut places: IndexMap<&str, f64> = IndexMap::new();
    for issue in issues {
        if issue.state.is_empty() || issue.state == UNKNOWN_STATE {
            continue;
        }
        let place = issue.state_order.map_or(f64::INFINITY, |order| order.get());
        let known = places.entry(&issue.state).or_insert(place);
        *known = known.min(place);
    }
    let mut places: Vec<_> = places.into_iter().collect();
    places.sort_by(|(one, one_place), (other, other_place)| {
        one_place
            .total_cmp(other_place)
            .then_with(|| js::compare_units(one, other))
    });
    places
        .into_iter()
        .map(|(state, _)| state.to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::ExternalIssue;
    use serde_json::json;

    use super::{IssueFilters, LoadedIssue};

    /// With thousands of items, a text made anew for each key would hold up the typing.
    #[test]
    fn what_the_search_looks_in_is_made_once_for_each_item() {
        let issue: ExternalIssue = serde_json::from_value(json!({
            "externalId": "42",
            "externalSource": "github_issues",
            "externalUrl": "https://example.com/issues/42",
            "title": "Merge the lists",
            "body": "",
            "labels": ["bug"],
            "assignee": null,
            "state": "open",
            "stateCategory": "open",
            "createdAt": "2026-01-01T00:00:00.000Z",
            "updatedAt": "2026-01-01T00:00:00.000Z",
            "alreadyImported": false,
            "attachmentCount": 0,
        }))
        .expect("an issue");
        let loaded = [LoadedIssue::from(issue)];
        // Stands for the text that the first key made. A text made anew would have the title.
        let made = loaded[0].0.haystack.set("kept from before".to_owned());
        made.expect("nobody has looked in it yet");
        for (typed, found) in [("k", 1), ("kept", 1), ("merge", 0)] {
            let filters = IssueFilters {
                text: typed.to_owned(),
                ..IssueFilters::default()
            };
            let left = filters.leave(&loaded);
            assert_eq!(left.len(), found, "{typed}");
        }
    }
}

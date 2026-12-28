//! The links added to and taken off a task before it is saved.

use std::collections::HashSet;

use kangentic_shared_domain::issue_links::issue_link_key;
use kangentic_shared_types::{TaskIssueLink, TaskIssueLinkChanges};

/// The links as they show: the saved ones that are not taken off, then the added ones. Each issue shows once.
#[must_use]
pub fn preview_issue_links(
    saved: &[TaskIssueLink],
    draft: &TaskIssueLinkChanges,
) -> Vec<TaskIssueLink> {
    let removed = draft.remove.as_deref().unwrap_or_default();
    let mut shown: Vec<TaskIssueLink> = saved
        .iter()
        .filter(|link| !removed.contains(&link.url))
        .cloned()
        .collect();
    let mut seen: HashSet<String> = shown.iter().map(|link| issue_link_key(&link.url)).collect();
    for link in draft.add.iter().flatten() {
        if seen.insert(issue_link_key(&link.url)) {
            shown.push(link.clone());
        }
    }
    shown
}

/// Adds a link. One that is saved and was taken off comes back instead.
#[must_use]
pub fn draft_add_issue_link(
    draft: &TaskIssueLinkChanges,
    link: &TaskIssueLink,
    saved: &[TaskIssueLink],
) -> TaskIssueLinkChanges {
    let mut draft = draft.clone();
    let key = issue_link_key(&link.url);
    let is_same = |other: &&TaskIssueLink| issue_link_key(&other.url) == key;
    let saved_urls: Vec<&String> = saved.iter().filter(is_same).map(|link| &link.url).collect();
    if let Some(first) = saved_urls.first() {
        let mut remove = draft.remove.clone().unwrap_or_default();
        if saved_urls.iter().any(|url| !remove.contains(url)) {
            return draft;
        }
        let restored = if saved_urls.contains(&&link.url) {
            &link.url
        } else {
            *first
        };
        remove.retain(|url| url != restored);
        // As in the original, the list stays when it is empty.
        draft.remove = Some(remove);
        return draft;
    }
    let add = draft.add.get_or_insert_default();
    if !add.iter().any(|added| is_same(&added)) {
        add.push(link.clone());
    }
    draft
}

/// Takes a link off. One that was never saved only leaves the draft.
#[must_use]
pub fn draft_remove_issue_link(
    draft: &TaskIssueLinkChanges,
    url: &str,
    saved: &[TaskIssueLink],
) -> TaskIssueLinkChanges {
    let mut add = draft.add.clone().unwrap_or_default();
    add.retain(|link| link.url != url);
    let mut remove = draft.remove.clone().unwrap_or_default();
    let is_saved = saved.iter().any(|link| link.url == url);
    if is_saved && !remove.iter().any(|removed| removed == url) {
        remove.push(url.to_owned());
    }
    TaskIssueLinkChanges {
        add: (!add.is_empty()).then_some(add),
        remove: (!remove.is_empty()).then_some(remove),
    }
}

#[must_use]
pub fn has_issue_link_changes(draft: &TaskIssueLinkChanges) -> bool {
    let adds = draft.add.as_ref().is_some_and(|add| !add.is_empty());
    adds || draft
        .remove
        .as_ref()
        .is_some_and(|remove| !remove.is_empty())
}

/// One change to a draft, made to the draft as it is when the change arrives.
#[derive(Debug, Clone, PartialEq)]
pub enum IssueLinkEdit {
    Add {
        link: TaskIssueLink,
        saved: Vec<TaskIssueLink>,
    },
    Remove {
        url: String,
        saved: Vec<TaskIssueLink>,
    },
}

impl IssueLinkEdit {
    #[must_use]
    pub fn apply(&self, draft: &TaskIssueLinkChanges) -> TaskIssueLinkChanges {
        match self {
            Self::Add { link, saved } => draft_add_issue_link(draft, link, saved),
            Self::Remove { url, saved } => draft_remove_issue_link(draft, url, saved),
        }
    }
}

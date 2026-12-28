//! Versions, where releases are, and the announcements.

mod announcements;

use std::cmp::Ordering;

pub use announcements::{
    ANNOUNCEMENT_ARCHIVE_CAP, ANNOUNCEMENTS_URL, AnnouncementTargetContext, append_to_archive,
    compare_core_versions, count_unread_announcements, mark_archive_entry_read, parse_announcement,
    parse_announcements_feed, select_active_announcements,
};

use crate::js;

pub const RELEASES_PAGE_URL: &str = "https://github.com/Kangentic/kangentic/releases";

/// The page of one release, or of all of them.
#[must_use]
pub fn release_page_url(version: Option<&str>) -> String {
    match version {
        None | Some("") => RELEASES_PAGE_URL.to_owned(),
        Some(version) => format!(
            "{RELEASES_PAGE_URL}/tag/v{}",
            js::encode_uri_component(version)
        ),
    }
}

/// The numbers of `1.2.3`. A part that does not start with a number is 0.
fn numbers(core: &str) -> Vec<f64> {
    core.split('.')
        .map(|part| js::parse_int(part).unwrap_or(0.0))
        .collect()
}

/// Compares part by part. A part one of them does not have is 0.
fn compare_numbers(left: &[f64], right: &[f64]) -> Ordering {
    let part = |numbers: &[f64], index: usize| numbers.get(index).copied().unwrap_or(0.0);
    (0..left.len().max(right.len()))
        .filter_map(|index| part(left, index).partial_cmp(&part(right, index)))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// Compares two versions, `1.2.3-beta.10` and the like, as semver does. One `v` in front does not count.
#[must_use]
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let split = |version: &str| {
        let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
        let (core, prerelease) = version.split_once('-').unwrap_or((version, ""));
        (numbers(core), prerelease.to_owned())
    };
    let (left, right) = (split(left), split(right));
    compare_numbers(&left.0, &right.0).then_with(|| match (left.1.as_str(), right.1.as_str()) {
        (left, right) if left == right => Ordering::Equal,
        // A release comes after its own prereleases.
        ("", _) => Ordering::Greater,
        (_, "") => Ordering::Less,
        (left, right) => compare_prereleases(left, right),
    })
}

fn compare_prereleases(left: &str, right: &str) -> Ordering {
    let number = |identifier: &str| -> Option<f64> {
        js::is_digits(identifier)
            .then(|| identifier.parse().ok())
            .flatten()
    };
    let (mut left, mut right) = (left.split('.'), right.split('.'));
    loop {
        let order = match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(left), Some(right)) if left == right => continue,
            (Some(left), Some(right)) => match (number(left), number(right)) {
                // As in the original, `1` and `01` end the comparison as equal.
                (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(Ordering::Equal),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => js::compare_units(left, right),
            },
        };
        return order;
    }
}

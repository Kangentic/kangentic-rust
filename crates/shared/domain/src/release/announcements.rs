//! The announcements feed: what a feed says, which of it is for this app, and what the user has read.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_i18n::compare_text;
use kangentic_shared_types::{
    Announcement, AnnouncementArchiveEntry, AnnouncementLink, AnnouncementPlatform,
    AnnouncementSection, Number, OrUnknown, StringEnum,
};
use serde_json::{Map, Value};

use super::{compare_numbers, numbers};
use crate::js;

pub const ANNOUNCEMENTS_URL: &str =
    "https://raw.githubusercontent.com/Kangentic/kangentic/main/announcements.json";

/// How many announcements are kept.
pub const ANNOUNCEMENT_ARCHIVE_CAP: usize = 50;

/// A text with more in it than spaces.
fn filled_text(object: &Map<String, Value>, key: &str) -> Option<String> {
    let text = object.get(key)?.as_str()?;
    (!js::trim(text).is_empty()).then(|| text.to_owned())
}

/// The objects of a list. Everything else in it is left out.
fn objects<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> impl Iterator<Item = &'a Map<String, Value>> {
    let list = object.get(key).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_object)
}

/// The links with a label and an `https` address.
fn parse_links(object: &Map<String, Value>) -> Vec<AnnouncementLink> {
    objects(object, "links")
        .filter_map(|link| {
            Some(AnnouncementLink {
                label: filled_text(link, "label")?,
                url: filled_text(link, "url").filter(|url| url.starts_with("https://"))?,
                qr: (link.get("qr") == Some(&Value::Bool(true))).then_some(true),
            })
        })
        .collect()
}

/// The sections with something in them.
fn parse_sections(object: &Map<String, Value>) -> Option<Vec<AnnouncementSection>> {
    let sections: Vec<AnnouncementSection> = objects(object, "sections")
        .map(|section| AnnouncementSection {
            heading: filled_text(section, "heading"),
            body: filled_text(section, "body"),
            links: Some(parse_links(section)).filter(|links| !links.is_empty()),
        })
        .filter(|section| *section != AnnouncementSection::default())
        .collect();
    (!sections.is_empty()).then_some(sections)
}

/// Reads one announcement. A field of the wrong kind counts as missing, and one the app does not know is
/// left out. `None` without an id, a title or a body.
#[must_use]
pub fn parse_announcement(raw: &Value) -> Option<Announcement> {
    let object = raw.as_object()?;
    let platforms = object.get("platforms").and_then(Value::as_array);
    Some(Announcement {
        id: filled_text(object, "id")?,
        title: filled_text(object, "title")?,
        body: filled_text(object, "body")?,
        links: parse_links(object),
        sections: parse_sections(object),
        min_version: filled_text(object, "minVersion"),
        max_version: filled_text(object, "maxVersion"),
        // A list with no platform the app knows stays, empty, so that nobody sees the announcement.
        platforms: platforms.map(|platforms| {
            platforms
                .iter()
                .filter_map(|platform| AnnouncementPlatform::from_text(platform.as_str()?))
                .map(OrUnknown::Known)
                .collect()
        }),
        published_at: filled_text(object, "publishedAt"),
        expires_at: filled_text(object, "expiresAt"),
        priority: object
            .get("priority")
            .and_then(Value::as_f64)
            .map(Number::new),
    })
}

/// Reads the feed without the announcements that are not valid. `None` for something that is no feed.
#[must_use]
pub fn parse_announcements_feed(raw: &Value) -> Option<Vec<Announcement>> {
    let feed = raw.as_object()?.get("announcements")?.as_array()?;
    Some(feed.iter().filter_map(parse_announcement).collect())
}

/// Compares two versions by their numbers alone: `0.4.0-beta.1` is equal to `0.4.0`, unlike in
/// [`compare_versions`](super::compare_versions).
#[must_use]
pub fn compare_core_versions(left: &str, right: &str) -> Ordering {
    let core = |version: &str| -> Vec<f64> {
        numbers(version.split(['-', '+']).next().unwrap_or_default())
            .into_iter()
            // A part too large for a number is 0 here, and not in `compare_versions`.
            .map(|part| if part.is_finite() { part } else { 0.0 })
            .collect()
    };
    compare_numbers(&core(left), &core(right))
}

/// The app an announcement may be for.
#[derive(Debug, Clone, Copy)]
pub struct AnnouncementTargetContext<'a> {
    pub app_version: &'a str,
    /// `win32`, `darwin`, `linux`, or another that no announcement names.
    pub platform: &'a str,
    pub now: Timestamp,
    /// The computer's, for a time that names none.
    pub time_zone: &'a TimeZone,
}

fn is_active(announcement: &Announcement, context: AnnouncementTargetContext<'_>) -> bool {
    let version = |limit: &Option<String>, out: Ordering| {
        limit
            .as_deref()
            .is_none_or(|limit| compare_core_versions(context.app_version, limit) != out)
    };
    // A time nobody can read hides the announcement.
    let time = |text: &Option<String>, is_in: fn(i64, i64) -> bool| {
        text.as_deref().is_none_or(|text| {
            js::parse_date(text, context.time_zone)
                .is_some_and(|time| is_in(time, context.now.as_millisecond()))
        })
    };
    let platforms = announcement.platforms.as_ref();
    version(&announcement.min_version, Ordering::Less)
        && version(&announcement.max_version, Ordering::Greater)
        && platforms.is_none_or(|platforms| {
            platforms
                .iter()
                .any(|platform| platform.as_str() == context.platform)
        })
        && time(&announcement.published_at, |published, now| {
            published <= now
        })
        && time(&announcement.expires_at, |expires, now| expires > now)
}

/// The announcements to show now: the highest priority first, then the newest, then by id.
#[must_use]
pub fn select_active_announcements(
    feed: &[Announcement],
    context: AnnouncementTargetContext<'_>,
) -> Vec<Announcement> {
    let priority = |announcement: &Announcement| announcement.priority.map_or(0.0, Number::get);
    let published = |announcement: &Announcement| {
        let published_at = announcement.published_at.as_deref();
        published_at
            .and_then(|text| js::parse_date(text, context.time_zone))
            .unwrap_or(0)
    };
    let mut active: Vec<Announcement> = feed
        .iter()
        .filter(|announcement| is_active(announcement, context))
        .cloned()
        .collect();
    active.sort_by(|first, second| {
        priority(second)
            .partial_cmp(&priority(first))
            .unwrap_or(Ordering::Equal)
            .then_with(|| published(second).cmp(&published(first)))
            .then_with(|| compare_text(&first.id, &second.id))
    });
    active
}

/// The archive with the active announcements in it: new ones first, unread, and known ones with their new
/// text in their old place. The oldest past `cap` are dropped.
#[must_use]
pub fn append_to_archive(
    existing: &[AnnouncementArchiveEntry],
    active: &[Announcement],
    now: Timestamp,
    cap: usize,
) -> Vec<AnnouncementArchiveEntry> {
    let active_by_id: HashMap<&str, &Announcement> = active
        .iter()
        .map(|announcement| (announcement.id.as_str(), announcement))
        .collect();
    let mut archived: HashSet<&str> = existing
        .iter()
        .map(|entry| entry.announcement.id.as_str())
        .collect();
    // From the end, because of two with one id the last counts.
    let mut archive: Vec<AnnouncementArchiveEntry> = active
        .iter()
        .rev()
        .filter(|announcement| archived.insert(&announcement.id))
        .map(|announcement| AnnouncementArchiveEntry {
            announcement: announcement.clone(),
            first_seen_at: js::to_iso_string(now),
            read_at: None,
        })
        .collect();
    archive.reverse();
    archive.extend(existing.iter().map(|entry| {
        let mut entry = entry.clone();
        if let Some(current) = active_by_id.get(entry.announcement.id.as_str()) {
            entry.announcement = (*current).clone();
        }
        entry
    }));
    archive.truncate(cap);
    archive
}

/// Marks an announcement as read now, and says whether it was unread.
pub fn mark_archive_entry_read(
    entries: &mut [AnnouncementArchiveEntry],
    announcement_id: &str,
    now: Timestamp,
) -> bool {
    let mut changed = false;
    for entry in entries
        .iter_mut()
        .filter(|entry| entry.announcement.id == announcement_id && entry.read_at.is_none())
    {
        entry.read_at = Some(js::to_iso_string(now));
        changed = true;
    }
    changed
}

#[must_use]
pub fn count_unread_announcements(entries: &[AnnouncementArchiveEntry]) -> usize {
    entries
        .iter()
        .filter(|entry| entry.read_at.is_none())
        .count()
}

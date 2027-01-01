//! A conversation cut by the columns its task was in: `route-slice.ts`.
//!
//! The tab of all shows every turn, with the column's name where each stay in one starts. The tab of a column
//! shows the turns of its own stays, each under its date.

use std::collections::{BTreeSet, HashMap};

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ConversationSessionMeta, TaskReportColumn, TaskReportRouteColumn, TranscriptBlock,
    TranscriptEntry, TranscriptSystemSubtype,
};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_stores_board::Shared;

use super::conversation_paging::TimeRange;
use super::entry::{Entry, EntryParts};

/// The tab with every turn.
pub const ALL_CONVERSATION_TAB: &str = "all";

/// The turns of a tab.
#[derive(Debug, Clone, Default)]
pub struct ConversationSlice {
    pub entries: Shared<Vec<Entry>>,
    /// The column behind each divider, by the divider's uuid.
    pub divider_columns: IndexMap<String, TaskReportColumn>,
    /// The dividers of a move into a column whose agent ran isolated.
    pub isolated_dividers: IndexSet<String>,
}

const ISOLATED_KEY_SEPARATOR: char = '\0';

/// The columns whose agent ran isolated, as one text that is equal for the same columns.
#[must_use]
pub fn isolated_swimlane_ids_key(sessions: &[ConversationSessionMeta]) -> String {
    let ids = sessions
        .iter()
        .filter_map(|session| session.isolated_swimlane_id.as_deref());
    let mut ids: Vec<&str> = ids
        .filter(|id| !id.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    ids.sort_by(|left, right| js::compare_units(left, right));
    ids.join(ISOLATED_KEY_SEPARATOR.encode_utf8(&mut [0; 1]))
}

#[must_use]
pub fn isolated_swimlane_ids_from_key(key: &str) -> IndexSet<String> {
    let ids = key.split(ISOLATED_KEY_SEPARATOR).map(str::to_owned);
    ids.filter(|_| !key.is_empty()).collect()
}

/// One time the task was in a column.
struct Stay {
    column: TaskReportColumn,
    started_at: String,
    start_ms: f64,
}

/// The divider above a stay in its column's tab.
#[must_use]
pub fn visit_divider_uuid(swimlane_id: &str, started_at: &str) -> String {
    format!("route-divider:visit:{swimlane_id}:{started_at}")
}

/// The divider above a stay in the tab of all.
fn move_divider_uuid(swimlane_id: &str, started_at: &str) -> String {
    format!("route-divider:move:{swimlane_id}:{started_at}")
}

/// All stays in the order they started. One whose start cannot be read is left out.
fn stays_of(route: &[TaskReportRouteColumn], time: &LocalTime) -> Vec<Stay> {
    let mut stays: Vec<Stay> = Vec::new();
    for route_column in route {
        for visit in &route_column.visits {
            let Some(start_ms) = js::parse_date(&visit.started_at, &time.zone) else {
                continue;
            };
            stays.push(Stay {
                column: TaskReportColumn {
                    swimlane_id: route_column.swimlane_id.clone(),
                    name: route_column.name.clone(),
                    color: route_column.color.clone(),
                    icon: route_column.icon.clone(),
                    role: route_column.role.clone(),
                },
                started_at: visit.started_at.clone(),
                start_ms: start_ms as f64,
            });
        }
    }
    stays.sort_by(|first, second| first.start_ms.total_cmp(&second.start_ms));
    stays
}

const MINUTE_MS: f64 = 60_000.0;

/// The stay a time falls into. A clock that knows only the minute may mean the stay that starts in that minute.
fn stay_index_at(stays: &[Stay], time_ms: f64, to_the_minute: bool) -> Option<usize> {
    if time_ms.is_nan() || time_ms <= 0.0 {
        return None;
    }
    let next = stays.partition_point(|stay| stay.start_ms <= time_ms);
    if to_the_minute
        && stays
            .get(next)
            .is_some_and(|stay| stay.start_ms < time_ms + MINUTE_MS)
    {
        return Some(next);
    }
    next.checked_sub(1)
}

/// The stay of each turn. A result belongs to the stay of its call, however late it comes.
fn assign_stays(entries: &[Entry], stays: &[Stay]) -> Vec<Option<usize>> {
    let mut stay_by_call: HashMap<&str, Option<usize>> = HashMap::new();
    let assign = |entry| {
        let entry: &TranscriptEntry = entry;
        if let TranscriptEntry::ToolResult { tool_use_id, .. } = entry
            && let Some(stay) = stay_by_call.get(tool_use_id.as_str())
        {
            return *stay;
        }
        let stay = stay_index_at(stays, entry.ts(), entry.is_to_the_minute());
        if let TranscriptEntry::Assistant { blocks, .. } = entry {
            for block in blocks {
                if let TranscriptBlock::ToolUse { id, .. } = block {
                    stay_by_call.insert(id, stay);
                }
            }
        }
        stay
    };
    entries.iter().map(|entry| &**entry).map(assign).collect()
}

fn divider_entry(uuid: String, time_ms: f64, text: String) -> Entry {
    Shared::new(TranscriptEntry::System {
        uuid,
        ts: time_ms.into(),
        ts_precision: None,
        subtype: TranscriptSystemSubtype::SessionBoundary.into(),
        text,
        origin: None,
        earlier_history: None,
    })
}

/// The turns of a tab, with its dividers. `loaded_from_ms` is where the loaded turns begin, when older ones are
/// not loaded. A stay that began before that gets no divider.
#[must_use]
pub fn slice_conversation_by_route(
    entries: &[Entry],
    route: &[TaskReportRouteColumn],
    tab: &str,
    isolated_swimlane_ids: &IndexSet<String>,
    loaded_from_ms: Option<f64>,
    time: &LocalTime,
) -> ConversationSlice {
    let stays = stays_of(route, time);
    let mut slice = ConversationSlice::default();
    if stays.is_empty() {
        slice.entries = Shared::new(entries.to_vec());
        return slice;
    }
    let shows_all = tab == ALL_CONVERSATION_TAB;
    let mut shown = Vec::with_capacity(entries.len());
    let mut open_stay = None;
    let mut pending: Option<(Entry, &TaskReportColumn)> = None;
    for (entry, stay_index) in entries.iter().zip(assign_stays(entries, &stays)) {
        let stay = stay_index.map(|index| &stays[index]);
        if !shows_all && stay.is_none_or(|stay| stay.column.swimlane_id != tab) {
            continue;
        }
        if let Some(stay) = stay {
            if stay_index != open_stay {
                open_stay = stay_index;
                let (column, started_at) = (&stay.column, stay.started_at.as_str());
                let (uuid, text) = if shows_all {
                    let uuid = move_divider_uuid(&column.swimlane_id, started_at);
                    (uuid, column.name.clone())
                } else {
                    let uuid = visit_divider_uuid(&column.swimlane_id, started_at);
                    (uuid, time.format_month_day_time(started_at))
                };
                let began_before = loaded_from_ms.is_some_and(|from| stay.start_ms < from);
                pending =
                    (!began_before).then(|| (divider_entry(uuid, stay.start_ms, text), column));
                if pending.is_some() && entry.is_session_boundary() {
                    continue;
                }
            }
            if let Some((divider, column)) = pending.take() {
                let uuid = divider.uuid().to_owned();
                shown.push(divider);
                if shows_all && isolated_swimlane_ids.contains(&column.swimlane_id) {
                    slice.isolated_dividers.insert(uuid.clone());
                }
                slice.divider_columns.insert(uuid, column.clone());
            }
        }
        shown.push(entry.clone());
    }
    slice.entries = Shared::new(shown);
    slice
}

/// When the task was in a column. Each stay ends where the next one, in any column, starts.
#[must_use]
pub fn column_time_ranges(
    route: &[TaskReportRouteColumn],
    swimlane_id: &str,
    time: &LocalTime,
) -> Vec<TimeRange> {
    let stays = stays_of(route, time);
    let ranges = stays.iter().enumerate();
    ranges
        .filter(|(_, stay)| stay.column.swimlane_id == swimlane_id)
        .map(|(index, stay)| TimeRange {
            start: stay.start_ms,
            end: stays
                .get(index + 1)
                .map_or(f64::INFINITY, |next| next.start_ms),
        })
        .collect()
}

/// The first turn of a stay in its column's tab.
#[must_use]
pub fn first_entry_of_stay(
    slice: &ConversationSlice,
    swimlane_id: &str,
    started_at: &str,
) -> Option<String> {
    let divider = visit_divider_uuid(swimlane_id, started_at);
    let index = slice
        .entries
        .iter()
        .position(|entry| entry.uuid() == divider)?;
    Some(slice.entries.get(index + 1)?.uuid().to_owned())
}

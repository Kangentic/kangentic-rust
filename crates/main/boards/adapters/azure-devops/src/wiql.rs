//! The queries for work items: `wiql.ts`.

use jiff::tz::TimeZone;
use kangentic_shared_domain::js::{parse_date, trim};
use kangentic_shared_types::ImportFetchInputState;

use crate::js::to_iso_string;

/// `AZURE_CLOSED_STATES`: the states of work that is over.
pub(super) const CLOSED_STATES: [&str; 4] = ["Closed", "Done", "Removed", "Resolved"];
const CLOSED_STATE_LIST: &str = "'Closed', 'Done', 'Removed', 'Resolved'";
const ONE_DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Which work items to list.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct WorkItemQuery<'call> {
    pub(super) project: &'call str,
    pub(super) state: Option<ImportFetchInputState>,
    pub(super) search: Option<&'call str>,
    pub(super) iteration: Option<&'call str>,
    pub(super) changed_since: Option<&'call str>,
}

/// `escapeWiqlString`
fn escape(value: &str) -> String {
    value.replace('\'', "''")
}

/// `changedSinceDateLiteral`: the day before, because Azure compares whole days here, in the time zone of
/// the account.
fn changed_since_date(changed_since: &str) -> Option<String> {
    // The app's own timestamps, which are all in UTC.
    let changed_since = parse_date(trim(changed_since), &TimeZone::UTC)?;
    let mut day = to_iso_string(changed_since - ONE_DAY_MS)?;
    day.truncate(10);
    Some(day)
}

fn conditions(query: &WorkItemQuery<'_>) -> Vec<String> {
    let mut conditions = vec![format!(
        "[System.TeamProject] = '{}'",
        escape(query.project)
    )];
    if let Some(iteration) = query.iteration.filter(|iteration| !iteration.is_empty()) {
        conditions.push(format!(
            "[System.IterationPath] UNDER '{}'",
            escape(iteration)
        ));
    }
    conditions
}

fn after(id: Option<i64>) -> Option<String> {
    id.map(|id| format!("[System.Id] > {id}"))
}

/// `buildWiqlQuery`: everything about the work items with an id past `after_id`.
pub(super) fn work_items(query: &WorkItemQuery<'_>, after_id: Option<i64>) -> String {
    let mut conditions = conditions(query);
    match query.state {
        Some(ImportFetchInputState::Open) => {
            conditions.push(format!("[System.State] NOT IN ({CLOSED_STATE_LIST})"));
        }
        Some(ImportFetchInputState::Closed) => {
            conditions.push(format!("[System.State] IN ({CLOSED_STATE_LIST})"));
        }
        Some(ImportFetchInputState::All) | None => {}
    }
    let search = trim(query.search.unwrap_or_default());
    if !search.is_empty() {
        conditions.push(format!("[System.Title] CONTAINS '{}'", escape(search)));
    }
    if let Some(day) = query.changed_since.and_then(changed_since_date) {
        conditions.push(format!("[System.ChangedDate] >= '{day}'"));
    }
    conditions.extend(after(after_id));
    format!(
        concat!(
            "SELECT [System.Id], [System.Title], [System.Description], [System.State],",
            "   [System.Tags], [System.AssignedTo], [System.CreatedDate],",
            "   [System.ChangedDate], [System.WorkItemType],",
            "   [Microsoft.VSTS.Common.Priority],",
            "   [Microsoft.VSTS.TCM.ReproSteps],",
            "   [Microsoft.VSTS.TCM.SystemInfo],",
            "   [Microsoft.VSTS.Common.AcceptanceCriteria]",
            " FROM WorkItems WHERE {} ORDER BY [System.Id]",
        ),
        conditions.join(" AND ")
    )
}

/// `buildWorkItemIdsWiql`: only the ids.
pub(super) fn work_item_ids(query: &WorkItemQuery<'_>, after_id: Option<i64>) -> String {
    let mut conditions = conditions(query);
    conditions.extend(after(after_id));
    format!(
        "SELECT [System.Id] FROM WorkItems WHERE {} ORDER BY [System.Id]",
        conditions.join(" AND ")
    )
}

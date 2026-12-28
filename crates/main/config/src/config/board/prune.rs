//! Takes a deleted column out of the board's profiles (`prune-profile-references.ts`).
//!
//! It works on the file's own JSON, so what this build does not know in a profile is kept.

use kangentic_shared_domain::js::trim;
use serde::Serialize;
use serde_json::Value;

use super::file::BoardFileError;
use crate::config::Values;
use crate::outside::{ErrorReports, ReportLevel, ReportTags, caught_error};

/// The source of every report about the board's files.
pub(crate) const REPORT_SOURCE: &str = "board_config";

/// What was taken out of the profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrunedReferences {
    pub removed_entries: usize,
    pub cleared_plan_exit_targets: usize,
}

/// Takes the column out of `profiles`, and writes them when that changed one. A write that fails is only
/// logged, because the column is gone by then.
pub(crate) fn prune_deleted_column(
    mut profiles: Vec<Values>,
    column_id: &str,
    column_name: &str,
    reports: &dyn ErrorReports,
    write: impl FnOnce(Vec<Values>) -> Result<(), BoardFileError>,
) -> PrunedReferences {
    let pruned = prune(&mut profiles, column_id, column_name);
    if pruned == PrunedReferences::default() {
        return pruned;
    }
    match write(profiles) {
        Ok(()) => pruned,
        Err(error) => not_pruned(&error, reports),
    }
}

/// The profiles are as they were, because their file could not be written.
pub(crate) fn not_pruned(error: &BoardFileError, reports: &dyn ErrorReports) -> PrunedReferences {
    if !matches!(error, BoardFileError::Unreadable(_)) {
        let tags = ReportTags::from([("stage", "profile_prune".to_owned())]);
        reports.report(
            REPORT_SOURCE,
            &caught_error(error),
            tags,
            ReportLevel::Warning,
        );
    }
    tracing::warn!("[BOARD_CONFIG] Deleted column left in Board Profiles: {error}");
    PrunedReferences::default()
}

/// `Object.entries` as an object again: a list and a text, which only a hand edit leaves, go by their places.
fn entries(value: Option<Value>) -> Values {
    let by_place = |(place, value)| (usize::to_string(&place), value);
    match value {
        Some(Value::Object(members)) => members,
        Some(Value::Array(items)) => items.into_iter().enumerate().map(by_place).collect(),
        Some(Value::String(text)) => {
            // By UTF-16 units. Half of an emoji is U+FFFD here, because JSON in Rust cannot hold one.
            let units = text.encode_utf16();
            let unit = |unit| Value::from(String::from_utf16_lossy(&[unit]));
            units.map(unit).enumerate().map(by_place).collect()
        }
        _ => Values::new(),
    }
}

fn prune(profiles: &mut [Values], column_id: &str, column_name: &str) -> PrunedReferences {
    let normalized = |name: &str| trim(name).to_lowercase();
    let deleted = normalized(column_name);
    let mut pruned = PrunedReferences::default();
    for profile in profiles {
        let mut columns = entries(profile.get_mut("columns").map(Value::take));
        if columns.shift_remove(column_id).is_some() {
            pruned.removed_entries += 1;
        }
        for entry in columns.values_mut().filter_map(Value::as_object_mut) {
            let target = entry.get("planExitTarget").and_then(Value::as_str);
            if target.is_some_and(|target| normalized(target) == deleted) {
                entry.shift_remove("planExitTarget");
                pruned.cleared_plan_exit_targets += 1;
            }
        }
        profile.insert("columns".to_owned(), columns.into());
    }
    pruned
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::Reports;
    use kangentic_port_fixtures::load;
    use kangentic_shared_content::error_reporting::refusal::RefusalError;
    use serde_json::json;

    #[test]
    fn takes_the_column_out_of_every_profile() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-prune-profiles") {
            let (id, name): (String, String) = (case.argument(1), case.argument(2));
            let mut written = Value::Null;
            let pruned = prune_deleted_column(
                case.argument(0),
                &id,
                &name,
                &Reports::default(),
                |profiles| {
                    written = json!(profiles);
                    Ok(())
                },
            );
            case.assert_returns(&(pruned, written));
        }
    }

    /// `prune-profile-references.test.ts`: a refused write is no defect, and any other failure is reported.
    #[test]
    fn a_failed_write_is_told_apart_from_a_refused_one() {
        let profiles = || {
            vec![Values::from_iter([(
                "columns".to_owned(),
                json!({ "gone": {} }),
            )])]
        };
        let failed = BoardFileError::Write(crate::disk::DiskError {
            syscall: crate::disk::Syscall::Open,
            path: "kangentic.json".into(),
            target: None,
            source: std::io::ErrorKind::PermissionDenied.into(),
        });
        let refused = BoardFileError::Unreadable(RefusalError::new("no"));
        for (error, reported) in [
            (
                failed,
                vec!["board_config Error stage=profile_prune warning"],
            ),
            (refused, vec![]),
        ] {
            let reports = Reports::default();
            let pruned = prune_deleted_column(profiles(), "gone", "Gone", &reports, |_| Err(error));
            assert_eq!(pruned, PrunedReferences::default());
            assert_eq!(reports.caught(), reported);
        }
    }
}

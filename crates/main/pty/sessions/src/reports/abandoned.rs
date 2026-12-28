//! `abandoned-launches.ts`: the starts that a quit cut short, reported by the next run of the app.
//!
//! A report cannot be sent while the app quits, so their tags are written to a file.

use std::io;
use std::path::Path;

use kangentic_agent_common::files::{Files, is_not_found};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_config::config::atomic_write_json;
use kangentic_config::disk::{Disk, DiskError};
use serde_json::{Value, json};

use super::launch::LaunchReporter;
use crate::words::fixed_pattern;

/// How many starts one quit records.
const MAX_RECORDED_LAUNCHES: usize = 8;

/// `recordAbandonedLaunches(filePath, launches)`
///
/// # Errors
/// When the file cannot be written.
pub fn record_abandoned_launches(
    disk: &dyn Disk,
    file: &Path,
    launches: &[Tags],
) -> Result<(), DiskError> {
    if launches.is_empty() {
        return Ok(());
    }
    let recorded = &launches[..launches.len().min(MAX_RECORDED_LAUNCHES)];
    atomic_write_json(disk, file, &json!(recorded))
}

/// `isSafeTags(value)`: the file is on the user's disk, so only what looks like a tag is sent.
fn safe_tags_of(value: &Value) -> Option<Tags> {
    let tags = value.as_object()?.iter().map(|(name, tag)| {
        let tag = tag.as_str().filter(|tag| {
            fixed_pattern!("^[a-z_]{1,32}$").is_match(name)
                && fixed_pattern!("^[0-9A-Za-z._+<>-]{1,64}$").is_match(tag)
        })?;
        Some((name.clone(), tag.to_owned()))
    });
    tags.collect()
}

/// `reportAbandonedLaunches(filePath)`: the file goes first, so that no start is reported twice.
///
/// # Errors
/// When the file cannot be deleted. Nothing is reported then.
pub fn report_abandoned_launches(
    files: &dyn Files,
    file: &str,
    reporter: &LaunchReporter,
) -> io::Result<()> {
    let Ok(contents) = files.read_text(file) else {
        return Ok(());
    };
    files.remove_file(file).or_else(|error| {
        if is_not_found(&error) {
            Ok(())
        } else {
            Err(error)
        }
    })?;
    let Ok(Value::Array(launches)) = serde_json::from_str(&contents) else {
        return Ok(());
    };
    for tags in launches
        .iter()
        .take(MAX_RECORDED_LAUNCHES)
        .filter_map(safe_tags_of)
    {
        reporter.report_recorded_abandoned_launch(tags);
    }
    Ok(())
}

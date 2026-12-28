//! `worktree-copy-worker.ts`: one copy, where its end takes nothing else along.
//!
//! What it is told and what it answers are messages, so it does not care whether they cross a thread or a
//! process.

use kangentic_agent_common::Platform;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::copy_entries::{
    COPY_LIMITS, CopyEntriesRequest, CopyEntriesResult, CopyLimits, copy_entries,
};
use crate::disk::WorktreeDisk;
use crate::error::WorktreeError;

/// `CopyMessage`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum WorktreeCopyMessage {
    /// Copy this.
    Copy {
        /// What to copy.
        request: CopyEntriesRequest,
    },
}

/// `WorktreeCopyAnswer`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorktreeCopyAnswer {
    /// It is done.
    Result {
        /// What came of it.
        result: CopyEntriesResult,
    },
    /// It failed.
    Failed {
        /// Why.
        message: String,
        /// Whether the list was over a limit.
        over_limit: bool,
    },
}

/// What the worker does with a message, which blocks. One it does not know gets no answer.
///
/// Electron ends a copy by ending the process. A worker on a thread asks `is_ended` between two files.
#[must_use]
pub fn answer_copy_message(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    message: &Value,
    is_ended: &(dyn Fn() -> bool + Sync),
) -> Option<WorktreeCopyAnswer> {
    answer_within(disk, platform, message, COPY_LIMITS, is_ended)
}

fn answer_within(
    disk: &dyn WorktreeDisk,
    platform: Platform,
    message: &Value,
    limits: CopyLimits,
    is_ended: &(dyn Fn() -> bool + Sync),
) -> Option<WorktreeCopyAnswer> {
    if message.get("type").and_then(Value::as_str) != Some("copy") {
        return None;
    }
    let check = || {
        if is_ended() {
            return Err(WorktreeError::plain("The worktree copy was ended"));
        }
        Ok(())
    };
    let copied = WorktreeCopyMessage::deserialize(message)
        .map_err(|error| WorktreeError::plain(error.to_string()))
        .and_then(|WorktreeCopyMessage::Copy { request }| {
            copy_entries(disk, platform, &request, limits, &check)
        });
    Some(match copied {
        Ok(result) => WorktreeCopyAnswer::Result { result },
        Err(error) => WorktreeCopyAnswer::Failed {
            message: error.to_string(),
            over_limit: matches!(error, WorktreeError::CopyLimit(_)),
        },
    })
}

/// The cases of `tests/unit/worktree-copy-worker.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FaultyDisk, TempFolder};
    use serde_json::json;

    #[test]
    fn answers_a_copy_and_nothing_else() {
        let folder = TempFolder::new();
        folder.write("project/a.txt", "a");
        folder.make_folder("worktree");
        let request = json!({
            "projectPath": folder.at("project"),
            "worktreePath": folder.at("worktree"),
            "entries": ["a.txt"],
            "linkedFolders": [],
        });
        let disk = FaultyDisk::default();
        let answer = |message: Value| {
            let answer = answer_copy_message(&disk, Platform::current(), &message, &|| false);
            answer.map(|answer| serde_json::to_value(answer).unwrap())
        };
        let copy = json!({ "type": "copy", "request": request });
        assert_eq!(
            answer(copy.clone()),
            Some(
                json!({ "type": "result", "result": { "copied": 1, "unchanged": 0, "skippedLinks": 0 } })
            )
        );
        for unknown in [
            json!({ "type": "other", "request": request }),
            json!({ "request": request }),
            Value::Null,
            json!("copy"),
        ] {
            assert_eq!(answer(unknown), None);
        }
        let ended = answer_copy_message(&disk, Platform::current(), &copy, &|| true);
        assert!(matches!(ended, Some(WorktreeCopyAnswer::Failed { .. })));
        // Without what to copy, it says that it failed.
        assert_eq!(answer(json!({ "type": "copy" })).unwrap()["type"], "failed");
        folder.write("project/a.txt", "longer");
        disk.fail_always("copyfile", "a.txt", "EBUSY");
        let failed = answer(copy).unwrap();
        assert_eq!(
            (&failed["type"], &failed["overLimit"]),
            (&json!("failed"), &json!(false))
        );
        assert!(failed["message"].as_str().unwrap().starts_with("EBUSY: "));
    }

    #[test]
    fn says_when_a_list_is_over_a_limit() {
        let folder = TempFolder::new();
        folder.write("project/data/a.txt", "a");
        folder.write("project/data/b.txt", "b");
        folder.make_folder("worktree");
        let message = json!({ "type": "copy", "request": {
            "projectPath": folder.at("project"),
            "worktreePath": folder.at("worktree"),
            "entries": ["data"],
            "linkedFolders": [],
        } });
        let limits = CopyLimits {
            files: 1,
            ..COPY_LIMITS
        };
        let answer = answer_within(
            &FaultyDisk::default(),
            Platform::current(),
            &message,
            limits,
            &|| false,
        );
        assert_eq!(
            serde_json::to_value(answer).unwrap(),
            json!({ "type": "failed", "message": "data has over 1 files", "overLimit": true })
        );
    }
}

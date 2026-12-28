//! Which requests the link may send twice, when a drop lost the answer.

use serde_json::Value;

/// Requests that read, or that leave the host the same however often they run.
const REPEAT_SAFE_METHODS: [&str; 23] = [
    "hostInfo",
    "snapshot",
    "readFile",
    "pathPresence",
    "listeningPorts",
    "programInfo",
    "getScrollback",
    "getScrollbackForRenderer",
    "getSerializedFrame",
    "getSeedFrame",
    "getRawScrollback",
    "getOutputPeek",
    "getPromptDraft",
    "drainWrites",
    "rebind",
    "watchHooks",
    "unwatchHooks",
    "watchFiles",
    "unwatchFiles",
    "writeFileRaw",
    "jsonPatch",
    "removeEmptyDirectories",
    "pruneVersions",
];

/// Whether a second run of the request is the same as one. A write that expects what a file holds is not: its
/// own first run would be a conflict.
#[must_use]
pub fn is_repeat_safe_request(method: &str, params: &Value) -> bool {
    if REPEAT_SAFE_METHODS.contains(&method) {
        return true;
    }
    let writes = params.get("files").and_then(Value::as_array);
    method == "writeFiles"
        && writes.is_some_and(|files| files.iter().all(|file| file.get("expect").is_none()))
}

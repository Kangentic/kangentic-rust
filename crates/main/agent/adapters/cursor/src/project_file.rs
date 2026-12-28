//! The files in a project's `.cursor` that the app adds to and takes itself out of again.

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{Files, is_not_found};
use kangentic_shared_domain::js;
use serde_json::Value;

use crate::json::Record;

pub(super) enum ProjectFile {
    Absent,
    /// The whole file, and the object in it that the app adds to, which may be missing.
    Usable {
        config: Record,
        part: Record,
    },
    Unusable,
}

pub(super) fn path_of(directory: &str, name: &str, platform: Platform) -> String {
    platform.join(&[directory, ".cursor", name])
}

/// Reads the file and takes the object under `key` out of it.
pub(super) fn read(files: &dyn Files, path: &str, key: &str) -> ProjectFile {
    let text = match files.read_text(path) {
        Ok(text) => text,
        Err(error) if is_not_found(&error) => return ProjectFile::Absent,
        Err(_) => return ProjectFile::Unusable,
    };
    // Half an emoji is refused here, unlike in the original, because writing the file back would lose it.
    let Ok(Value::Object(config)) = serde_json::from_str(&text) else {
        return ProjectFile::Unusable;
    };
    let part = match config.get(key) {
        None | Some(Value::Null) => Record::new(),
        Some(Value::Object(part)) => part.clone(),
        Some(_) => return ProjectFile::Unusable,
    };
    ProjectFile::Usable { config, part }
}

/// Puts the object back under `key`, where it was, or takes the key out when nothing is left in it.
pub(super) fn put_back(config: &mut Record, key: &str, part: Record) {
    if part.is_empty() {
        config.shift_remove(key);
    } else {
        config.insert(key.to_owned(), Value::Object(part));
    }
}

pub(super) fn write(files: &dyn Files, path: &str, config: Record) -> std::io::Result<()> {
    files.write(
        path,
        js::stringify_pretty(&Value::Object(config)).as_bytes(),
    )
}

/// `fs.rmSync(path, { force: true })`
pub(super) fn remove(files: &dyn Files, path: &str) -> std::io::Result<()> {
    files.remove_file(path).or_else(|error| {
        let is_gone = is_not_found(&error);
        if is_gone { Ok(()) } else { Err(error) }
    })
}

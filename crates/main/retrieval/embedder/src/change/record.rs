//! The files a session changed, as the index holds them (`change-record.ts`): one document for each
//! conversation, read from its indexed text and not from its transcript, which may be gone.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::js_regex::{JsRegex, escape};
use kangentic_agent_launch::hooks::FileChangeTool;
use kangentic_i18n::compare_text;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::chunk::passages;

/// One more when the text or its passages change, so that every session is read again.
pub const CHANGE_RECORD_VERSION: u32 = 1;
const CHUNK_UNITS: usize = 1_600;
/// The first line of every passage, not only of the first.
pub const CHANGE_HEADER: &str = "Files changed:";
/// Folders whose files are not the repository's work.
const IGNORED_ROOTS: [&str; 3] = [".kangentic/", ".git/", "node_modules/"];

/// The files these passages of a conversation say were changed, and how often. A path that was cut off is left
/// out.
pub fn changed_files_from_chunk_texts<'text>(
    texts: impl IntoIterator<Item = &'text str>,
    tools: &[FileChangeTool],
) -> IndexMap<String, u64> {
    static TOOL_LINE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^Tool: (\S+) (.*)$", "m"));
    let mut files = IndexMap::new();
    if tools.is_empty() {
        return files;
    }
    let paths: HashMap<&str, JsRegex> = tools
        .iter()
        .map(|entry| {
            let field = escape(&entry.path_field);
            let source = format!(r#""{field}":"((?:[^"\\]|\\.)*)""#);
            (entry.tool.as_str(), JsRegex::new(&source, ""))
        })
        .collect();
    for text in texts {
        for line in TOOL_LINE.captures_iter(text) {
            let part = |group| line.get(group).map_or("", |part| part.as_str());
            let written = paths.get(part(1)).and_then(|path| path.group(part(2), 1));
            let path = written
                .and_then(|path| serde_json::from_str::<String>(&format!("\"{path}\"")).ok());
            if let Some(path) = path.filter(|path| !path.is_empty()) {
                *files.entry(path).or_insert(0) += 1;
            }
        }
    }
    files
}

/// A changed file's path in its repository. None for a file outside it, and for one that is not its work.
///
/// A task's worktree is a folder inside the repository, so what comes after that folder is the path, whichever
/// worktree it was.
#[must_use]
pub fn repo_relative_path(
    raw_path: &str,
    project_path: Option<&str>,
    platform: Platform,
) -> Option<String> {
    strip_to_repository(&raw_path.replace('\\', "/"), project_path, platform).filter(|relative| {
        !relative.is_empty() && !IGNORED_ROOTS.iter().any(|root| relative.starts_with(root))
    })
}

fn strip_to_repository(
    path: &str,
    project_path: Option<&str>,
    platform: Platform,
) -> Option<String> {
    static WORKTREE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\/\.kangentic\/worktrees\/[^/]+\/(.+)$", ""));
    static ABSOLUTE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^([A-Za-z]:\/|\/)", ""));
    if let Some(inside) = WORKTREE.group(path, 1) {
        return Some(inside.to_owned());
    }
    if let Some(project_path) = project_path.filter(|path| !path.is_empty()) {
        let root = format!("{}/", project_path.replace('\\', "/").trim_end_matches('/'));
        let fold = |path: &str| {
            if platform.is_windows() {
                path.to_lowercase()
            } else {
                path.to_owned()
            }
        };
        if fold(path).starts_with(&fold(&root)) {
            // Counted in the root as it was written, and in UTF-16, as the original counts.
            let rest: Vec<u16> = path.encode_utf16().skip(js::length(&root)).collect();
            return Some(String::from_utf16_lossy(&rest));
        }
    }
    let climbs_out = path == ".." || path.starts_with("../");
    (!ABSOLUTE.is_match(path) && !climbs_out).then(|| path.to_owned())
}

/// The words of a path in lower case: its folders, its name, and the parts of a name such as `TerminalPane`. So
/// a question that says "terminal pane" finds the file by its words too.
#[must_use]
pub fn path_words(path: &str) -> IndexSet<String> {
    static EXTENSION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.[A-Za-z0-9]+$", ""));
    static BETWEEN: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"[/._\-\s]+", ""));
    BETWEEN
        .split(&EXTENSION.replace(path, ""))
        .into_iter()
        .flat_map(camel_case_parts)
        .map(str::to_lowercase)
        .filter(|word| js::length(word) > 1 && word != "src")
        .collect()
}

/// `part.split(/(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])/)`
fn camel_case_parts(name: &str) -> Vec<&str> {
    let bytes = name.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    for index in 1..bytes.len() {
        let (before, here) = (bytes[index - 1], bytes[index]);
        let starts_word = here.is_ascii_uppercase()
            && (before.is_ascii_lowercase()
                || before.is_ascii_digit()
                || (before.is_ascii_uppercase()
                    && bytes.get(index + 1).is_some_and(u8::is_ascii_lowercase)));
        if starts_word {
            parts.push(&name[start..index]);
            start = index;
        }
    }
    parts.push(&name[start..]);
    parts
}

/// A file with how often it was changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ChangedFile {
    pub path: String,
    pub changes: u64,
}

/// The changed files as passages, the most changed first. None for a session that changed nothing.
#[must_use]
pub fn change_record_chunks(mut files: Vec<ChangedFile>, at: Option<Number>) -> Vec<ChunkInput> {
    files.sort_by(|left, right| {
        Reverse(left.changes)
            .cmp(&Reverse(right.changes))
            .then_with(|| compare_text(&left.path, &right.path))
    });
    let mut texts = Vec::new();
    let mut lines = String::new();
    let mut units = js::length(CHANGE_HEADER);
    for ChangedFile { path, .. } in files {
        let words: Vec<String> = path_words(&path).into_iter().collect();
        let line = if words.is_empty() {
            path
        } else {
            format!("{path} ({})", words.join(" "))
        };
        let line_units = js::length(&line);
        if !lines.is_empty() && units + 1 + line_units > CHUNK_UNITS {
            texts.push(format!("{CHANGE_HEADER}{lines}"));
            lines.clear();
            units = js::length(CHANGE_HEADER);
        }
        lines.push('\n');
        lines.push_str(&line);
        units += 1 + line_units;
    }
    if !lines.is_empty() {
        texts.push(format!("{CHANGE_HEADER}{lines}"));
    }
    passages(texts, "record", at)
}

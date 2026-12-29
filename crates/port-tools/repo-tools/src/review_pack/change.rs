//! Reads what `git diff --unified=0` prints.

use indexmap::IndexMap;

use crate::patterns::pattern;

#[derive(Clone, Debug, Default)]
pub struct Hunk {
    /// The first line of it in the file as it is now. With a length of 0 the line that the removed ones stood below.
    pub new_start: usize,
    pub new_length: usize,
    pub removed: Vec<String>,
    pub added: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct FileChange {
    pub is_new: bool,
    pub is_deleted: bool,
    pub is_binary: bool,
    pub renamed_from: Option<String>,
    pub mode: Option<(String, String)>,
    pub hunks: Vec<Hunk>,
}

/// Every changed file by its path, a deleted one by the path it had.
pub struct ChangeRecord {
    pub files: IndexMap<String, FileChange>,
    /// What is of a file whose name could not be read, such as one with a quote in it.
    pub unread: Vec<String>,
}

/// `diff --git a/P b/P`. A change without lines, such as one of the mode, names its path only here.
fn same_path(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("diff --git a/")?;
    let length = rest
        .len()
        .checked_sub(3)
        .filter(|both| *both > 0 && both % 2 == 0)?
        / 2;
    let path = rest.get(..length)?;
    (rest.get(length..)?.strip_prefix(" b/") == Some(path)).then_some(path)
}

/// The change of one file, and its path when that can be read.
fn file(block: &str) -> (Option<String>, FileChange) {
    let hunk_head = pattern(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@");
    let mut change = FileChange::default();
    let (mut old_path, mut new_path, mut renamed_to) = (None, None, None);
    let (mut old_mode, mut new_mode) = (None, None);
    let mut lines = block
        .strip_suffix('\n')
        .unwrap_or(block)
        .split('\n')
        .peekable();
    let first = lines.next().unwrap_or_default();
    while let Some(line) = lines.next_if(|line| !line.starts_with("@@ ")) {
        let after = |start: &str| line.strip_prefix(start).map(str::to_owned);
        if line == "--- /dev/null" || line.starts_with("new file mode ") {
            change.is_new = true;
        } else if line == "+++ /dev/null" || line.starts_with("deleted file mode ") {
            change.is_deleted = true;
        } else if line.starts_with("Binary files ") || line.starts_with("GIT binary patch") {
            change.is_binary = true;
        } else {
            for (start, place) in [
                ("rename from ", &mut change.renamed_from),
                ("rename to ", &mut renamed_to),
                ("old mode ", &mut old_mode),
                ("new mode ", &mut new_mode),
                ("--- a/", &mut old_path),
                ("+++ b/", &mut new_path),
            ] {
                if let Some(mut text) = after(start) {
                    // Git ends a name with a space in it on a tab here.
                    if start.ends_with('/') && text.ends_with('\t') {
                        text.pop();
                    }
                    *place = Some(text);
                }
            }
        }
    }
    change.mode = old_mode.zip(new_mode);
    for line in lines {
        if let Some(head) = hunk_head.captures(line) {
            let number = |at| head.get(at).and_then(|text| text.as_str().parse().ok());
            change.hunks.push(Hunk {
                new_start: number(1).unwrap_or_default(),
                new_length: number(2).unwrap_or(1),
                ..Hunk::default()
            });
        } else if let Some(hunk) = change.hunks.last_mut() {
            // `\ No newline at end of file` is about the line above it.
            if let Some(text) = line.strip_prefix('-') {
                hunk.removed.push(text.to_owned());
            } else if let Some(text) = line.strip_prefix('+') {
                hunk.added.push(text.to_owned());
            }
        }
    }
    let path = new_path
        .or(old_path.filter(|_| change.is_deleted))
        .or(renamed_to)
        .or_else(|| same_path(first).map(str::to_owned));
    (path, change)
}

impl ChangeRecord {
    pub fn read(diff: &str) -> Self {
        let mut blocks: Vec<String> = Vec::new();
        for line in diff.split_inclusive('\n') {
            match blocks.last_mut() {
                Some(block) if !line.starts_with("diff --git ") => block.push_str(line),
                _ => blocks.push(line.to_owned()),
            }
        }
        let mut record = Self {
            files: IndexMap::new(),
            unread: Vec::new(),
        };
        for block in blocks.into_iter().filter(|block| !block.trim().is_empty()) {
            match file(&block) {
                (Some(path), change) => drop(record.files.insert(path, change)),
                (None, _) => record.unread.push(block),
            }
        }
        record
    }
}

//! `count-lines.ts`: the lines of a file, as git counts the ones a new file adds.

use std::collections::HashSet;
use std::convert::Infallible;
use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use kangentic_shared_content::error_reporting::handled_error_copy::{error_code_of, error_name_of};

use crate::git::{node_error, on_disk};
use crate::git_worktree_report::{code_of_error, facts_of};

/// `BINARY_CHECK_BYTES`
const BINARY_CHECK_BYTES: usize = 8192;

/// `LARGE_FILE_CAP_BYTES`
const LARGE_FILE_CAP_BYTES: usize = 20 * 1024 * 1024;

/// How many files are read at a time.
pub const LINE_COUNT_CONCURRENCY: usize = 32;

/// `LineCountResult`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LineCount {
    /// Its lines.
    pub insertions: u64,
    /// It holds no text.
    pub binary: bool,
    /// It is bigger than what was read, so it has more lines.
    pub truncated: bool,
}

fn count_newlines(bytes: &[u8]) -> u64 {
    let unfinished = bytes.last().is_some_and(|last| *last != b'\n');
    bytes
        .iter()
        .map(|byte| u64::from(*byte == b'\n'))
        .sum::<u64>()
        + u64::from(unfinished)
}

/// `countFileLines(absolutePath)`. It reads the disk, so it blocks. Of the original's three calls the disk
/// has two here, and a read that fails says `open`.
pub fn count_file_lines(files: &dyn Files, path: &str) -> Result<LineCount, NodeError> {
    let stat = files
        .stat(path)
        .map_err(|error| node_error(&error, "stat", path))?;
    if stat.kind != EntryKind::File {
        return Ok(LineCount::default());
    }
    let cap = LARGE_FILE_CAP_BYTES as u64;
    let length = usize::try_from(stat.size.min(cap)).unwrap_or(LARGE_FILE_CAP_BYTES);
    let bytes = files
        .read_start(path, length)
        .map_err(|error| node_error(&error, "open", path))?;
    if bytes.iter().take(BINARY_CHECK_BYTES).any(|byte| *byte == 0) {
        return Ok(LineCount {
            binary: true,
            ..LineCount::default()
        });
    }
    Ok(LineCount {
        insertions: count_newlines(&bytes),
        binary: false,
        truncated: stat.size > cap,
    })
}

/// `isMissingPathError(error)`: the file went away, or a folder is in its place.
#[must_use]
pub fn is_missing_path_error(error: &(dyn Error + 'static)) -> bool {
    matches!(
        code_of_error(error).as_deref(),
        Some("ENOENT" | "ENOTDIR" | "EISDIR")
    )
}

/// `firstOfEachFailure`: lets the first failure of each class and code through.
#[derive(Debug, Default)]
pub struct FirstOfEachFailure(Mutex<HashSet<String>>);

impl FirstOfEachFailure {
    /// Whether none like it came before.
    pub fn is_first(&self, error: &(dyn Error + 'static)) -> bool {
        let error = facts_of(error).error;
        let key = format!(
            "{}:{}",
            error_name_of(&error),
            error_code_of(&error).unwrap_or_default()
        );
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key)
    }
}

/// `countLinesInFiles(absolutePaths, onUncounted)`: one count for each path, in their order. A file that
/// cannot be read counts as empty, and is told of unless it is gone.
pub async fn count_lines_in_files(
    files: &Arc<dyn Files>,
    paths: &[String],
    on_uncounted: impl Fn(&NodeError),
) -> Vec<LineCount> {
    let counted = map_with_concurrency(paths, LINE_COUNT_CONCURRENCY, |path, _| {
        let (path, on_uncounted) = (path.clone(), &on_uncounted);
        async move {
            let counted = on_disk(files, move |files| count_file_lines(files, &path)).await;
            Ok::<_, Infallible>(counted.unwrap_or_else(|error| {
                if !is_missing_path_error(&error) {
                    on_uncounted(&error);
                }
                LineCount::default()
            }))
        }
    });
    match counted.await {
        Ok(counts) => counts,
        Err(never) => match never {},
    }
}

/// The cases of `tests/unit/count-lines.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{GitDirectoryMissingError, PlainError};
    use crate::test_support::ScriptedFiles;
    use kangentic_agent_common::files::SystemFiles;

    fn lines(insertions: u64) -> LineCount {
        LineCount {
            insertions,
            ..LineCount::default()
        }
    }

    fn count(contents: &[u8]) -> LineCount {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("file.txt");
        std::fs::write(&path, contents).unwrap();
        count_file_lines(&SystemFiles, path.to_str().unwrap()).unwrap()
    }

    #[test]
    fn counts_a_last_line_with_and_without_an_end() {
        assert_eq!(count(b"a\nb\nc\n"), lines(3));
        assert_eq!(count(b"a\nb\nc"), lines(3));
        assert_eq!(count(b""), lines(0));
    }

    #[test]
    fn takes_a_zero_byte_near_the_start_for_no_text() {
        let binary = LineCount {
            binary: true,
            ..LineCount::default()
        };
        assert_eq!(count(b"a\0b\nc"), binary);
        // `BINARY_CHECK_BYTES` is where it stops looking.
        let mut late = vec![b'x'; BINARY_CHECK_BYTES + 1];
        late[BINARY_CHECK_BYTES] = 0;
        assert_eq!(count(&late), lines(1));
        late[BINARY_CHECK_BYTES - 1] = 0;
        assert_eq!(count(&late), binary);
    }

    #[test]
    fn reads_no_more_of_a_big_file_than_the_cap() {
        let count = count(&b"a\n".repeat(LARGE_FILE_CAP_BYTES / 2 + 1000));
        assert_eq!(count.insertions, LARGE_FILE_CAP_BYTES as u64 / 2);
        assert!(count.truncated && !count.binary);
    }

    /// The file got shorter after the look at its size.
    #[test]
    fn counts_only_what_was_read() {
        let files = ScriptedFiles::holding(5, b"a\nb");
        assert_eq!(count_file_lines(&files, "short.txt").unwrap(), lines(2));
    }

    #[tokio::test]
    async fn counts_a_folder_and_a_lost_file_as_empty() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("notes.txt"), "a\nb\n").unwrap();
        std::fs::create_dir(folder.path().join("nested")).unwrap();
        let paths = ["notes.txt", "nested", "deleted.txt"]
            .map(|name| folder.path().join(name).to_str().unwrap().to_owned());
        let files: Arc<dyn Files> = Arc::new(SystemFiles);
        let told = Mutex::new(Vec::new());
        let counts = count_lines_in_files(&files, &paths, |error| {
            told.lock().unwrap().push(error.to_string());
        })
        .await;
        assert_eq!(counts, [lines(2), lines(0), lines(0)]);
        assert!(told.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn tells_of_a_file_it_could_not_read_and_counts_the_rest() {
        let files =
            ScriptedFiles::holding(6, b"a\nb\nc\n").failing("held.txt", ScriptedFiles::busy());
        let files: Arc<dyn Files> = Arc::new(files);
        let told = Mutex::new(Vec::new());
        let paths = ["held.txt", "notes.txt"].map(str::to_owned);
        let counts = count_lines_in_files(&files, &paths, |error| {
            told.lock().unwrap().push(error.to_string());
        })
        .await;
        assert_eq!(counts, [lines(0), lines(3)]);
        let told = told.into_inner().unwrap();
        assert_eq!(told, ["EBUSY: resource busy or locked, open 'held.txt'"]);
    }

    #[tokio::test]
    async fn opens_a_few_files_at_a_time() {
        let scripted = Arc::new(ScriptedFiles::holding(4, b"1\n2\n").slow());
        let files: Arc<dyn Files> = Arc::clone(&scripted) as _;
        let paths: Vec<String> = (0..200).map(|index| format!("file-{index}.txt")).collect();
        let counts = count_lines_in_files(&files, &paths, |_| {}).await;
        assert_eq!(counts, vec![lines(2); 200]);
        assert!((2..=LINE_COUNT_CONCURRENCY).contains(&scripted.most_open_at_once()));
    }

    #[tokio::test]
    async fn gives_each_count_to_its_own_file() {
        let folder = tempfile::tempdir().unwrap();
        let paths: Vec<String> = (0..100)
            .map(|index| {
                let path = folder.path().join(format!("{index}.txt"));
                // The first ones take the longest.
                std::fs::write(&path, "a\n".repeat((100 - index) * 100)).unwrap();
                path.to_str().unwrap().to_owned()
            })
            .collect();
        let files: Arc<dyn Files> = Arc::new(SystemFiles);
        let counts = count_lines_in_files(&files, &paths, |_| {}).await;
        let expected: Vec<LineCount> = (0..100).map(|index| lines((100 - index) * 100)).collect();
        assert_eq!(counts, expected);
    }

    #[test]
    fn lets_the_first_of_each_failure_through() {
        let with_code = |code: &str| NodeError {
            message: format!("{code}: no, open 'x'"),
            code: Some(code.to_owned()),
        };
        let filter = FirstOfEachFailure::default();
        assert!(filter.is_first(&with_code("EMFILE")));
        assert!(!filter.is_first(&with_code("EMFILE")));
        assert!(filter.is_first(&with_code("EBUSY")));
        assert!(!filter.is_first(&with_code("EMFILE")));
        // The class counts too, and an error without a code is a kind of its own.
        assert!(filter.is_first(&PlainError::new("first")));
        assert!(!filter.is_first(&PlainError::new("second")));
        assert!(filter.is_first(&GitDirectoryMissingError::default()));
    }
}

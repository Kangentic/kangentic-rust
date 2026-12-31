//! Which boards on screen a new version can keep, so a board whose page did not change is not loaded again.

use std::collections::HashSet;

use kangentic_shared_content::artifacts::canvas_manifest::{CANVAS_MANIFEST_FILE, CanvasBoard};
use kangentic_shared_content::artifacts::local_artifacts::VersionDigest;
use kangentic_shared_domain::js::compare_units;

/// A board on screen.
#[derive(Debug, Clone, Copy)]
pub struct ShownBoard<'viewer> {
    pub board: &'viewer CanvasBoard,
    /// Its page has loaded and said its height.
    pub loaded: bool,
    /// Someone played it, so its page may no longer be as it was drawn.
    pub played: bool,
}

/// A text that is the same for two versions when every file their boards may load is the same. `None` when
/// a file has no hash.
#[must_use]
pub fn linked_files_key<'viewer>(
    digest: &VersionDigest,
    boards: impl IntoIterator<Item = &'viewer CanvasBoard>,
) -> Option<String> {
    let pages: HashSet<&str> = boards
        .into_iter()
        .map(|board| board.file.as_str())
        .collect();
    let mut files: Vec<_> = digest.files.iter().collect();
    files.sort_by(|(left, _), (right, _)| compare_units(left, right));
    let linked = files
        .into_iter()
        .filter(|(file, _)| *file != CANVAS_MANIFEST_FILE && !pages.contains(file.as_str()));
    let lines: Option<Vec<String>> = linked
        .map(|(file, hash)| hash.as_ref().map(|hash| format!("{file}\n{hash}")))
        .collect();
    Some(lines?.join("\n"))
}

/// For each board of the next version, the one on screen it can keep.
#[must_use]
pub fn boards_to_keep(
    shown: &[ShownBoard<'_>],
    shown_digest: Option<&VersionDigest>,
    next: &[CanvasBoard],
    next_digest: Option<&VersionDigest>,
) -> Vec<Option<usize>> {
    let load_all = vec![None; next.len()];
    let (Some(shown_digest), Some(next_digest)) = (shown_digest, next_digest) else {
        return load_all;
    };
    if shown.is_empty() {
        return load_all;
    }
    let shown_linked = linked_files_key(shown_digest, shown.iter().map(|entry| entry.board));
    if shown_linked.is_none() || shown_linked != linked_files_key(next_digest, next) {
        return load_all;
    }
    let hash_in = |digest: &VersionDigest, file: &str| digest.files.get(file).cloned().flatten();
    let mut taken = HashSet::new();
    let keep = |board: &CanvasBoard| {
        let hash = hash_in(next_digest, &board.file)?;
        let index = shown.iter().enumerate().position(|(index, candidate)| {
            !taken.contains(&index)
                && candidate.loaded
                && !candidate.played
                && candidate.board == board
                && hash_in(shown_digest, &candidate.board.file).as_ref() == Some(&hash)
        })?;
        taken.insert(index);
        Some(index)
    };
    next.iter().map(keep).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Shown {
        board: CanvasBoard,
        loaded: bool,
        played: bool,
    }

    #[derive(Deserialize)]
    struct Version<Board> {
        boards: Vec<Board>,
        digest: Option<VersionDigest>,
    }

    #[test]
    fn names_the_linked_files() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "linked-files-key") {
            let boards = case.argument::<Vec<CanvasBoard>>(1);
            case.assert_returns(&linked_files_key(&case.argument(0), &boards));
        }
    }

    #[test]
    fn keeps_the_boards_that_did_not_change() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "boards-to-keep") {
            let shown: Version<Shown> = case.argument(0);
            let next: Version<CanvasBoard> = case.argument(1);
            let entries: Vec<_> = shown
                .boards
                .iter()
                .map(|entry| ShownBoard {
                    board: &entry.board,
                    loaded: entry.loaded,
                    played: entry.played,
                })
                .collect();
            case.assert_returns(&boards_to_keep(
                &entries,
                shown.digest.as_ref(),
                &next.boards,
                next.digest.as_ref(),
            ));
        }
    }
}

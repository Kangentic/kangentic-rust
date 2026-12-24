//! `spare-worktree.ts`

/// `isSpareWorktreeFolder(folderName)`: whether only a spare worktree has such a name.
#[must_use]
pub fn is_spare_worktree_folder(folder_name: &str) -> bool {
    folder_name.strip_prefix("spare_").is_some_and(|random| {
        random.len() == 8
            && random
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

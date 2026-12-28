//! The folders an agent keeps something about, outside or inside a project.

mod holds;
mod made;
mod projects;
mod relocation;

pub use holds::{SharedFolderHolds, shared_folder_key};
pub use made::{
    folder_exists, gone_kangentic_made_folders, is_kangentic_made_folder,
    kangentic_made_folder_owner, preview_project_root, still_gone,
};
pub use projects::{list_project_folders, no_folder_holds};
pub use relocation::{
    RelocationPathPair, RewriteOptions, SerialLock, atomic_write_file_with_backup,
    collect_relocation_pairs, rename_or_merge_directory,
};

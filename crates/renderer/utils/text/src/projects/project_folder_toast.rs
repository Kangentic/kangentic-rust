//! Says that a folder Kangentic was deleting is still there.

use std::rc::Rc;

use kangentic_i18n::{t, text};
use kangentic_shared_types::ProjectFolderLeft;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};

use crate::open::{OpeningToast, OpeningToasts};

/// The name at the end of a path, which can come from a computer with the other separator.
fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// The toast stays, because the core tries for a long time before it says so and the user may have looked away. It names
/// the entry that keeps the folder there, when one does, and a click on it shows that with `show_item_in_folder`.
fn toast_folder_left(
    title: String,
    folder_left: &ProjectFolderLeft,
    toasts: &dyn OpeningToasts,
    show_item_in_folder: Rc<dyn Fn(&str)>,
) {
    let folder_path = &folder_left.path;
    let blocked_path = folder_left.blocked_path.as_ref();
    let entry_name = blocked_path
        .map(|path| name_of(path))
        .filter(|name| !name.is_empty());
    let message = match entry_name {
        Some(name) => text!("{entryName} inside it can't be deleted.", entryName = name),
        None => text!("{folderPath} is still on disk.", folderPath = folder_path),
    };
    let shown = blocked_path.unwrap_or(folder_path).clone();
    toasts.add_opening_toast(OpeningToast {
        toast: TimedToastInput {
            title,
            message: Some(message.show()),
            reported: Some(folder_left.reported),
            variant: ToastVariant::Error,
        },
        is_persistent: true,
        on_open: Rc::new(move || show_item_in_folder(&shown)),
    });
}

/// A deleted project's folder stayed.
pub fn toast_project_folder_left(
    folder_left: &ProjectFolderLeft,
    toasts: &dyn OpeningToasts,
    show_item_in_folder: Rc<dyn Fn(&str)>,
) {
    let title = t!("Couldn't delete project folder");
    toast_folder_left(title, folder_left, toasts, show_item_in_folder);
}

/// The worktree of a task that moved to Done stayed.
pub fn toast_worktree_folder_left(
    folder_left: &ProjectFolderLeft,
    toasts: &dyn OpeningToasts,
    show_item_in_folder: Rc<dyn Fn(&str)>,
) {
    let title = t!("Couldn't delete worktree folder");
    toast_folder_left(title, folder_left, toasts, show_item_in_folder);
}

//! Says that a deleted project's folder is still there.

use std::rc::Rc;

use kangentic_i18n::{t, text};
use kangentic_shared_types::ProjectFolderLeft;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};

use crate::open::{OpeningToast, OpeningToasts};

/// The toast stays, and a click on it shows the folder with `show_item_in_folder`.
pub fn toast_project_folder_left(
    folder_left: &ProjectFolderLeft,
    toasts: &dyn OpeningToasts,
    show_item_in_folder: Rc<dyn Fn(&str)>,
) {
    let folder_path = folder_left.path.clone();
    toasts.add_opening_toast(OpeningToast {
        toast: TimedToastInput {
            title: t!("Couldn't delete project folder"),
            message: Some(
                text!("{folderPath} is still on disk.", folderPath = &folder_path).show(),
            ),
            reported: Some(folder_left.reported),
            variant: ToastVariant::Error,
        },
        is_persistent: true,
        on_open: Rc::new(move || show_item_in_folder(&folder_path)),
    });
}

//! What a file attached to a task is called and looks like.

use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_ui_kit::IconData;
use kangentic_ui_kit::icon::{FILE, FILE_CODE, FILE_TEXT, IMAGE};
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};

use crate::outside::Outside;

pub const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;

/// The extension a pasted file of this type gets: `MEDIA_TYPE_EXT`.
#[must_use]
pub fn media_type_extension(media_type: &str) -> Option<&'static str> {
    Some(match media_type {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "application/pdf" => ".pdf",
        _ => return None,
    })
}

#[must_use]
pub fn is_image_media_type(media_type: &str) -> bool {
    media_type.starts_with("image/")
}

pub const PASTED_IMAGE_PREFIX: &str = "pasted-image-";
pub const PASTED_FILE_PREFIX: &str = "pasted-file-";

/// What the name of a pasted file starts with. A number follows.
#[must_use]
pub fn pasted_attachment_prefix(media_type: &str) -> &'static str {
    if is_image_media_type(media_type) {
        PASTED_IMAGE_PREFIX
    } else {
        PASTED_FILE_PREFIX
    }
}

fn pasted_index(prefix: &str, filename: &str) -> Option<u64> {
    let (number, _) = filename.strip_prefix(prefix)?.split_once('.')?;
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| number.parse().unwrap_or(u64::MAX))
}

/// The number of the next pasted file. `issued_highest` is the highest one given out so far, whose file may
/// not be among the names yet.
#[must_use]
pub fn reserve_next_pasted_index<Name: AsRef<str>>(
    prefix: &str,
    existing_filenames: &[Name],
    issued_highest: u64,
) -> u64 {
    let indexes = existing_filenames
        .iter()
        .filter_map(|filename| pasted_index(prefix, filename.as_ref()));
    indexes.fold(issued_highest, u64::max).saturating_add(1)
}

/// Opens an attachment and tells the user when it did not open. `opening` gives an empty text when it did,
/// and why not when main showed it in the file manager instead.
pub async fn open_attachment_with_toast(
    outside: &dyn Outside,
    filename: &str,
    opening: impl Future<Output = Result<String, CaughtError>>,
) {
    let message = match opening.await {
        Ok(error_message) if error_message.is_empty() => return,
        Ok(_) => t!("Showing it in the file manager instead."),
        Err(error) => outside.as_sentence(rejection_message(&error)),
    };
    outside.add_toast(TimedToastInput {
        title: t!("Couldn't open \"{filename}\"", filename = filename),
        message: Some(message),
        variant: ToastVariant::Warning,
        reported: None,
    });
}

#[must_use]
pub fn file_type_icon(media_type: &str) -> IconData {
    match media_type {
        "application/pdf" | "application/json" | "application/xml" => FILE_TEXT,
        "application/x-ipynb+json" => FILE_CODE,
        _ if media_type.starts_with("image/") => IMAGE,
        _ if media_type.starts_with("text/") => FILE_TEXT,
        _ => FILE,
    }
}

#[must_use]
pub fn file_type_label(media_type: &str) -> String {
    match media_type {
        "application/pdf" => t!("PDF Document", context: "file type"),
        "application/x-ipynb+json" => t!("Jupyter Notebook", context: "file type"),
        "application/json" => t!("JSON File", context: "file type"),
        "application/xml" => t!("XML File", context: "file type"),
        _ if media_type.starts_with("image/") => t!("Image", context: "file type"),
        _ if media_type.starts_with("text/") => t!("Text File", context: "file type"),
        _ => t!("File", context: "file type"),
    }
}

/// The type of a file, by the name for a notebook and else as the browser says. `browser_type` is
/// `File.type`.
#[must_use]
pub fn resolve_media_type(name: &str, browser_type: &str) -> String {
    let extension = name.rfind('.').map(|dot| name[dot..].to_lowercase());
    if extension.as_deref() == Some(".ipynb") {
        "application/x-ipynb+json".to_owned()
    } else if browser_type.is_empty() {
        "application/octet-stream".to_owned()
    } else {
        browser_type.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use futures_util::FutureExt;

    use super::*;

    /// The cases of `tests/unit/pasted-attachment-naming.test.ts`.
    #[test]
    fn a_pasted_file_never_gets_a_number_twice() {
        let next = |existing: &[&str], issued| {
            reserve_next_pasted_index(PASTED_IMAGE_PREFIX, existing, issued)
        };
        assert_eq!(next(&[], 0), 1);
        assert_eq!(next(&["pasted-image-1.png"], 0), 2);
        assert_eq!(next(&[], 1), 2);
        let two = ["pasted-image-1.png", "pasted-image-2.png"];
        assert_eq!(next(&two, 2), 3);
        assert_eq!(reserve_next_pasted_index(PASTED_FILE_PREFIX, &two, 0), 1);
        assert_eq!(next(&["pasted-image-7.png"], 0), 8);
        assert_eq!(next(&["pasted-image-1.png", "pasted-image-3.png"], 0), 4);
        let others = [
            "screenshot.png",
            "pasted-image-notanumber.png",
            "pasted-images-9.png",
        ];
        assert_eq!(next(&others, 0), 1);
        assert_eq!(reserve_next_pasted_index("a.b-", &["axb-4.png"], 0), 1);
        assert_eq!(reserve_next_pasted_index("a.b-", &["a.b-4.png"], 0), 5);
        assert_eq!(pasted_attachment_prefix("image/png"), PASTED_IMAGE_PREFIX);
        assert_eq!(
            pasted_attachment_prefix("application/pdf"),
            PASTED_FILE_PREFIX
        );
    }

    /// By the type, and a notebook by its name: a browser has no type for one.
    #[test]
    fn a_file_has_the_icon_and_the_name_of_its_type() {
        for (media_type, icon, label) in [
            ("image/svg+xml", IMAGE, "Image"),
            ("application/pdf", FILE_TEXT, "PDF Document"),
            ("application/x-ipynb+json", FILE_CODE, "Jupyter Notebook"),
            ("application/json", FILE_TEXT, "JSON File"),
            ("application/xml", FILE_TEXT, "XML File"),
            ("text/csv", FILE_TEXT, "Text File"),
            ("application/zip", FILE, "File"),
            ("", FILE, "File"),
        ] {
            assert!(file_type_icon(media_type) == icon, "{media_type}");
            assert_eq!(file_type_label(media_type), label);
        }
        for (name, browser_type, resolved) in [
            ("a.b.IPYNB", "application/json", "application/x-ipynb+json"),
            ("a.ipynb.txt", "text/plain", "text/plain"),
            ("Makefile", "", "application/octet-stream"),
        ] {
            assert_eq!(resolve_media_type(name, browser_type), resolved);
        }
    }

    #[derive(Default)]
    struct Told(RefCell<Vec<TimedToastInput>>);

    impl Outside for Told {
        fn add_toast(&self, toast: TimedToastInput) {
            self.0.borrow_mut().push(toast);
        }

        fn as_sentence(&self, reason: &str) -> String {
            format!("{reason}.")
        }
    }

    /// The cases of `tests/unit/attachment-open-with-toast.test.ts`.
    #[test]
    fn an_attachment_that_does_not_open_says_so() {
        let told = |filename: &str, answer: Result<String, CaughtError>| {
            let outside = Told::default();
            open_attachment_with_toast(&outside, filename, std::future::ready(answer))
                .now_or_never();
            outside.0.into_inner()
        };
        let toast = |title: &str, message: &str| {
            vec![TimedToastInput {
                title: title.to_owned(),
                message: Some(message.to_owned()),
                variant: ToastVariant::Warning,
                reported: None,
            }]
        };
        assert_eq!(told("report.pdf", Ok(String::new())), []);
        let no_app = "No application is registered for this file type".to_owned();
        let expected = toast(
            "Couldn't open \"archive.bin\"",
            "Showing it in the file manager instead.",
        );
        assert_eq!(told("archive.bin", Ok(no_app)), expected);
        let error = CaughtError {
            name: Some("Error".to_owned()),
            message: "Attachment not found".to_owned(),
            ..CaughtError::default()
        };
        let expected = toast("Couldn't open \"notes.bin\"", "Attachment not found.");
        assert_eq!(told("notes.bin", Err(error)), expected);
    }
}

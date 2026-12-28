use std::cell::RefCell;

use kangentic_ui_utils_board::chunk_load_error::*;
use kangentic_ui_utils_board::description_mentions::*;
use kangentic_ui_utils_board::external_issue_link::*;

use crate::check;

#[test]
fn description_mentions() {
    check("detect-description-mention-trigger", |case| {
        detect_description_mention_trigger(
            &case.argument::<String>(0),
            case.argument(1),
            case.argument(2),
        )
    });
    check("replace-description-range", |case| {
        replace_description_range(
            &case.argument::<String>(0),
            case.argument(1),
            case.argument(2),
            &case.argument::<String>(3),
        )
    });
    check("extend-mention-range", |case| {
        extend_description_mention_range_for_trailing_space(
            &case.argument::<String>(0),
            case.argument(1),
            &case.argument::<String>(2),
        )
    });
    check("basename-of-mention-path", |case| {
        basename_of_mention_path(&case.argument::<String>(0)).to_owned()
    });
}

#[derive(Default)]
struct OpenedByShell(RefCell<Vec<[String; 2]>>);

impl Shell for OpenedByShell {
    fn open_path(&self, path: &str) {
        self.0
            .borrow_mut()
            .push(["path".to_owned(), path.to_owned()]);
    }
    fn open_external(&self, url: &str) {
        self.0
            .borrow_mut()
            .push(["external".to_owned(), url.to_owned()]);
    }
}

#[test]
fn external_issue_links() {
    check("local-file-path-of", |case| {
        local_file_path_of(&case.argument::<String>(0))
    });
    check("is-local-note-link", |case| {
        is_local_note_link(&case.argument::<String>(0))
    });
    check("open-external-issue-link", |case| {
        let shell = OpenedByShell::default();
        open_external_issue_link(&case.argument::<String>(0), &shell);
        shell.0.into_inner()
    });
}

#[test]
fn chunk_load_errors() {
    check("is-chunk-load-error", |case| {
        is_chunk_load_error(&case.argument::<String>(0))
    });
}

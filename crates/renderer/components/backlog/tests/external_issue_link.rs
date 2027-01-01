//! What opens for the link of an issue, beside what the original answers.

use std::cell::RefCell;

use kangentic_port_fixtures::{Case, load};
use kangentic_ui_backlog::issue_links::external_issue_link::*;
use serde::Serialize;

/// Every case of one recording gives what `port` gives.
fn check<Answer: Serialize>(fixture: &str, port: impl Fn(&Case) -> Answer) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        case.assert_returns(&port(&case));
    }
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

//! What an agent is told of an attachment whose path is no text. For a file of this computer the words are those of
//! Node, which the original's read throws. For a file of a host the app says the same, and the original has words of its
//! own there.

use serde_json::json;

use super::world::{answers, answers_in};

/// No host is asked for what is no path.
#[test]
fn a_host_project_tells_an_attachment_that_names_no_path_the_same() {
    let state = json!({
        "remote": { "hostId": "host-1", "path": "/home/dev/a" },
        "host": { "listening": [], "files": {} },
    });
    let answered = answers_in(
        state.as_object().unwrap().clone(),
        &[(
            "create_backlog_task",
            json!({ "title": "New", "attachments": [{ "filePath": true }] }),
        )],
    );
    let message = answered[0]["message"].as_str().unwrap();
    assert!(
        message.ends_with("Received type boolean (true)"),
        "{message}"
    );
}

#[test]
fn an_attachment_that_names_no_path_is_told_as_node_tells_it() {
    let files = json!([{ "filename": "a.txt" }, { "filePath": 5 }]);
    let answered = answers(&[(
        "create_backlog_task",
        json!({ "title": "New", "attachments": files }),
    )]);
    let message = answered[0]["message"].as_str().unwrap();
    let said =
        "The \"path\" argument must be of type string or an instance of Buffer or URL. Received";
    assert!(
        message.ends_with(&format!(
            "2 files were not attached. undefined: {said} undefined; 5: {said} type number (5)"
        )),
        "{message}"
    );
}

//! A changed picture in a window of its own, which asks the core for it by itself.
use serde_json::json;

use super::files::usual_png;
use super::{SEED, asked_for, dimensions, expect_unchanged_answer, picture};
use crate::app::open_app;
use crate::expect::{expect, poll};
use crate::page::{Open, Page};

const PATH: &str = "shots/popout.png";

/// The window with what the core hands to it.
fn window_of_the_picture() -> Page {
    let files = json!({ "files": [usual_png(PATH)] });
    let descriptor = json!({
        "kind": "changes-file",
        "params": {
            "taskId": "task-image-diff",
            "projectId": "proj-image-diff",
            "filePath": PATH,
            "scope": "branch",
            "projectPath": "/mock/image-diff-test",
            "worktreePath": "/mock/worktrees/image-diff",
            "baseBranch": "main",
            "status": "M",
            "binary": true,
            "taskDisplayId": 1,
            "taskTitle": "Image Diff Task",
        },
    });
    let how = Open {
        size: Some((900, 700)),
        ..Open::default()
    };
    let script = format!(
        "window.__mockGitDiff = {files}; window.electronAPI.popOut.descriptor = {descriptor};"
    );
    open_app(&how, &[SEED, &script])
}

pub fn shows_the_picture() {
    let page = window_of_the_picture();
    expect(&picture(&page, "before"))
        .timeout(15_000)
        .to_be_visible();
    expect(&picture(&page, "after")).to_be_visible();
    expect(&dimensions(&page, "after")).to_have_text("40 x 80");
}

pub fn refreshes_with_fingerprints() {
    let page = window_of_the_picture();
    expect(&picture(&page, "after"))
        .timeout(15_000)
        .to_be_visible();
    let times = asked_for(&page, PATH).len();
    assert!(times > 0, "nobody asked for the picture");

    // The window listens for changes a little later than it shows the picture.
    poll(|| page.evaluate("() => typeof window.__mockFireDiffChanged === 'function'"))
        .timeout(8_000)
        .to_be(true);
    page.evaluate("() => { window.__mockFireDiffChanged(); }");
    expect_unchanged_answer(&page, PATH, times);
    expect(&dimensions(&page, "after")).to_have_text("40 x 80");
}

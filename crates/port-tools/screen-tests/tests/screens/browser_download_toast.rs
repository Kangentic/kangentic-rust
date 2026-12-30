//! A page in a Browser pane saves a file without asking, and an agent can cause that. Without these the user may never hear of it, or
//! may take half a file for a whole one.
use serde_json::json;

use crate::app::launch_page;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::runner::{File, shared};

pub const FILE: File = File::sharing(&[
    (
        "Browser pane download toast > toasts a completed download, and a click on the card shows it in its folder",
        completed,
    ),
    (
        "Browser pane download toast > toasts an interrupted download as a warning naming the file, with nothing to open",
        interrupted,
    ),
    (
        "Browser pane download toast > a cancelled download also toasts as \"didn't finish\"",
        cancelled,
    ),
]);

/// Tells the page how a download ended, and gives the notice that names the file.
#[track_caller]
fn finish_download(page: &Page, file: &str, state: &str) -> Locator {
    page.evaluate_with(
        "(download) => { window.__mockBrowser.emitDownloadDone(download); }",
        json!({
            "fileName": file, "filePath": format!("/mock/downloads/{file}"), "state": state,
        }),
    );
    page.get_by_test_id("toast").having_text(file)
}

fn completed() {
    let page = shared(launch_page);
    let toast = finish_download(&page, "report.pdf", "completed");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Downloaded");
    expect(&toast.get_by_test_id("toast-body")).to_have_text("report.pdf");
    expect(&toast).to_have_attribute("data-variant", "success");

    // A notice that goes by itself has no button. The card opens the folder.
    toast.click();
    poll(|| page.read::<Vec<String>>("() => window.__mockShowItemInFolderCalls ?? []", ())).until(
        |shown| {
            shown
                .iter()
                .any(|path| path == "/mock/downloads/report.pdf")
        },
    );
}

fn interrupted() {
    let page = shared(launch_page);
    let toast = finish_download(&page, "archive.zip", "interrupted");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Download didn't finish");
    expect(&toast.get_by_test_id("toast-body")).to_have_text("archive.zip");
    expect(&toast).to_have_attribute("data-variant", "warning");
    // Half a file has no folder to show. So the card takes no click, and what is under it does.
    expect(&toast).to_have_css("pointer-events", "none");
    // Only now. The notice goes by itself, and a wrong button would go with it.
    assert_eq!(toast.get_by_test_id("toast-action").count(), 0);
}

fn cancelled() {
    let page = shared(launch_page);
    let toast = finish_download(&page, "draft.docx", "cancelled");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-title")).to_have_text("Download didn't finish");
    expect(&toast).to_have_attribute("data-variant", "warning");
}

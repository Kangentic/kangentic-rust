//! An agent on an SSH host cannot read a file of this computer. A pasted image or a dropped file is copied to the host first, and the
//! terminal types where it lies there. When the copy fails it types nothing, and the user is told.
use serde_json::json;

use crate::app::{WINDOW, mark_first_output, open_app};
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "Files for a terminal on an SSH host > a pasted image and a dropped file type the host path, and a failed copy types nothing",
    types_the_place_on_the_host,
)]);

/// The app with the window of the task open, and the keyboard in its terminal.
#[track_caller]
fn launch() -> Page {
    let how = Open {
        switches: TERMINAL_TEXT,
        size: Some(WINDOW),
        ..Open::default()
    };
    let agent = OneAgent {
        lane: Some("Code Review"),
        task: json!({ "description": "d" }),
        ..OneAgent::default()
    };
    let clipboard = include_str!("seeds/terminal_host_file_place.js");
    let page = open_app(&how, &[&agent.seed(), clipboard]);
    page.wait_for_selector("text=Kangentic", 15_000);
    let lane = page.locator(r#"[data-swimlane-name="Code Review"]"#);
    lane.wait_visible(15_000);
    lane.locator("text=The one task").first().click();

    let dialog = page.get_by_test_id("task-detail-dialog");
    dialog.wait_visible(5_000);
    mark_first_output(&page, SESSION);
    let keys = dialog.locator(".xterm-helper-textarea").first();
    keys.wait_attached(8_000);
    keys.focus();
    page
}

#[track_caller]
fn drop_file(page: &Page, name: &str) {
    page.evaluate_with(
        r#"(name) => {
          const terminal = document.querySelector('.xterm-helper-textarea').closest('[data-testid="terminal-tab-container"]');
          const dataTransfer = new DataTransfer();
          dataTransfer.items.add(new File(['fake-bytes'], name, { type: 'text/plain' }));
          terminal.querySelector('.z-20')
            .dispatchEvent(new DragEvent('drop', { dataTransfer, bubbles: true, cancelable: true }));
        }"#,
        name,
    );
}

/// All that was typed into terminals.
#[track_caller]
fn typed(page: &Page) -> Vec<String> {
    page.read(
        "() => window.electronAPI.sessions.__writeCalls.map((call) => call.payload)",
        (),
    )
}

/// The files that were copied to the host, by their place on this computer.
#[track_caller]
fn copied(page: &Page) -> Vec<String> {
    page.read("() => window.__hostCopyCalls", ())
}

#[track_caller]
fn forget_what_came(page: &Page) {
    page.evaluate(
        "() => {
          window.electronAPI.sessions.__writeCalls.length = 0;
          window.__hostCopyCalls.length = 0;
        }",
    );
}

fn types_the_place_on_the_host() {
    let page = launch();

    forget_what_came(&page);
    page.press("Control+v");
    poll(|| typed(&page))
        .timeout(3_000)
        .to_be(["/srv/host-work/.kangentic/uploads/pasted-image-host.png"]);
    assert_eq!(
        copied(&page),
        ["/tmp/kangentic-clipboard/pasted-image-host.png"]
    );

    forget_what_came(&page);
    drop_file(&page, "notes.txt");
    poll(|| typed(&page))
        .timeout(3_000)
        .to_be(["/srv/host-work/.kangentic/uploads/notes.txt"]);
    assert_eq!(copied(&page), ["/mock/dropped/notes.txt"]);

    forget_what_came(&page);
    page.evaluate(
        "() => { window.__mockHostFiles = () => { throw new Error('The host is not connected.'); }; }",
    );
    drop_file(&page, "late.txt");
    let words = "Couldn't send the file to the host";
    expect(&page.get_by_test_id("toast-title").having_text(words))
        .timeout(3_000)
        .to_be_visible();
    assert_eq!(typed(&page), [""; 0]);
}

//! An agent deletes old conversations, and a task that is resumed after that begins a new one. The core says so with a notice, which can
//! come before the page has opened the project of the task. The words of the notice have tests of their own.
use serde_json::json;

use crate::board::toast_count_right_now;
use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, PROJECT};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "task:conversationExpired push > shows a held notice once its project becomes current",
    waits_for_its_project,
)]);

const OTHER_PROJECT: &str = "project-two";

/// The core keeps the notice and tells the page that there is one.
#[track_caller]
fn send_notice(page: &Page, project: &str, title: &str) {
    page.evaluate_with(
        "(notice) => { window.__mockFireConversationExpired(notice); }",
        json!({
            "taskId": format!("task-{title}"),
            "projectId": project,
            "taskTitle": title,
            "lastActiveAt": null,
        }),
    );
}

fn waits_for_its_project() {
    let page = OneAgent {
        without_session: true,
        after: "window.__mockPreConfigure((state) => {
          state.projects.push({ ...state.projects[0], id: 'project-two', name: 'Docs site', path: '/mock/docs-site' });
        });"
        .to_owned(),
        ..OneAgent::default()
    }
    .launch();
    let toast = |title: &str| page.get_by_test_id("toast").having_text(title);
    send_notice(&page, OTHER_PROJECT, "Held Task");
    send_notice(&page, PROJECT, "Barrier Task");
    // When the second one is there, the first one would be too.
    expect(&toast("Barrier Task")).to_be_visible();
    assert_eq!(toast_count_right_now(&page, "Held Task"), 0);

    // As the core opens a project by itself when the app starts.
    page.evaluate_with(
        "(project) => { window.__mockFireProjectAutoOpened(project); }",
        OTHER_PROJECT,
    );
    expect(&toast("Held Task")).to_be_visible();
}

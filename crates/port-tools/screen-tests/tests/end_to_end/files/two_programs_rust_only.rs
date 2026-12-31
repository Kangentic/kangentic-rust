//! A second core on the data folder of a program that runs. When it breaks, the board can lose cards or settings to it.
//!
//! Only the port has a core with a command of its own, and 0.74.0 lets a second one of itself in while it is tested.
use std::path::Path;

use serde_json::{Value, json};

use crate::board::{create_project, create_task, dismiss_onboarding, wait_for_board};
use crate::expect::poll;
use crate::folders::{Data, Project};
use crate::page::Page;
use crate::program::App;
use crate::runner::File;
use crate::steps::set_timeout;

pub const FILE: File = File::free(&[(
    "a second program on the same data folder ends by itself, and no card or setting is lost",
    loses_nothing,
)]);

/// The titles of all cards, in the order of their letters.
fn titles(page: &Page) -> Vec<String> {
    page.read(
        "async () => (await window.electronAPI.tasks.list()).map((task) => task.title).sort()",
        Value::Null,
    )
}

/// The two settings that this test changes.
fn changed_settings(page: &Page) -> Value {
    page.evaluate(
        "async () => {
          const config = await window.electronAPI.config.getGlobal();
          return { theme: config.theme, maxConcurrentSessions: config.agent.maxConcurrentSessions };
        }",
    )
}

/// What the disk calls a file. Another file in its place has another number.
#[cfg(unix)]
fn number_of(file: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(file).expect("the database").ino()
}

#[cfg(not(unix))]
fn number_of(file: &Path) -> u64 {
    unreachable!(
        "{} is in the test container, which is Linux",
        file.display()
    )
}

fn loses_nothing() {
    set_timeout(120_000);
    let name = "two-programs";
    let data = Data::new(name);
    let project = Project::new(name);
    data.write_settings(&json!({ "git": { "worktreesEnabled": false } }));
    let app = App::start(&data);
    let page = app.page();
    create_project(&app, &project);
    create_task(&page, "Written before", "");
    page.evaluate("() => window.electronAPI.config.set({ theme: 'light' })");
    let file = data.path().join("index.db");
    let database = number_of(&file);

    // Another build than the first, as after an update.
    let mut second = app.start_second(&["core", "another-build"]);
    poll(|| second.code()).timeout(30_000).to_be(Some(0));

    create_task(&page, "Written after", "");
    page.evaluate(
        "async () => {
          const config = await window.electronAPI.config.getGlobal();
          await window.electronAPI.config.set({ agent: { ...config.agent, maxConcurrentSessions: 3 } });
        }",
    );
    assert_eq!(number_of(&file), database);
    drop(page);
    app.close_until_gone();

    let app = App::start(&data);
    let page = app.page();
    app.open_by_path(project.path());
    page.reload();
    dismiss_onboarding(&page);
    wait_for_board(&page);
    assert_eq!(titles(&page), ["Written after", "Written before"]);
    assert_eq!(
        changed_settings(&page),
        json!({ "theme": "light", "maxConcurrentSessions": 3 })
    );
    drop(page);
    app.close_until_gone();
}

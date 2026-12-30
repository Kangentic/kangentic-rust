//! The name of a terminal's shell, with the app on Windows. A `bash` of this computer is Git Bash there, and one of a remote computer
//! is not. The name stands in three places, and each asks for itself where the project is.
use serde_json::{Value, json};

use crate::expect::expect;
use crate::locator::Find;
use crate::one_agent::{OneAgent, SESSION, context_bar, update_usage, usage};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Shell naming on a Windows desktop > a host's bash reads bash on every surface, never Git Bash",
        remote,
    ),
    (
        "Shell naming on a Windows desktop > a local project's bash still reads Git Bash on every surface",
        local,
    ),
]);

/// Opens a project that lives on this host, and finds the name in the tip of the terminal's tab, in the bar and in the bar's list.
#[track_caller]
fn expect_shell_named(host: &Value, name: &str) {
    let page = OneAgent {
        project: json!({ "remote": host }),
        session: json!({ "pid": null, "cwd": "/home/dev/api" }),
        before: "window.__mockPlatform = 'win32';".to_owned(),
        ..OneAgent::default()
    }
    .launch();
    assert_eq!(
        page.evaluate("() => window.electronAPI.platform"),
        json!("win32")
    );

    let tab = page.locator(&format!(
        "[data-testid=\"terminal-session-tab\"][data-session-id=\"{SESSION}\"]"
    ));
    expect(&tab).timeout(10_000).to_be_visible();
    expect(&tab).to_have_accessible_description(name);

    let bar = context_bar(&page);
    expect(&bar).timeout(10_000).to_be_visible();
    let mut said = usage(&json!({ "id": "claude-opus-5-5", "displayName": "Opus 5.5" }));
    said["toolCallCount"] = json!(42);
    update_usage(&page, &said);
    expect(&bar.locator(r#"[data-fold-id="shell"]"#)).to_have_text(name);

    // In a narrow window the shell goes into the list behind the bar's last button.
    page.set_viewport_size(760, 700);
    expect(&bar.locator(r#"[data-fold-id="shell"][data-folded]"#)).to_have_count(1);
    bar.get_by_test_id("context-bar-overflow").click();
    let list = page.get_by_test_id("context-bar-overflow-list");
    expect(&list).to_be_visible();
    expect(&list.locator(r#"[data-overflow-item="shell"]"#)).to_have_text(name);
}

fn remote() {
    expect_shell_named(
        &json!({ "hostId": "host-context-bar-shell", "path": "/home/dev/api" }),
        "bash",
    );
}

/// Without this one the other could pass because nothing ever says Git Bash.
fn local() {
    expect_shell_named(&Value::Null, "Git Bash");
}

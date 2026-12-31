//! What the terminal of a sign-in shows and takes. When it breaks, a user cannot read the address or type the code that a sign-in asks for,
//! and gets no account.
//!
//! The port draws the rows of this terminal on a canvas. So the test selects them with the mouse and copies them, and the agent writes down
//! what it gets. The container has no desktop that holds what the page copies, so the test reads it from the question to the core, and lays
//! the text to paste into the browser's own clipboard.
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::agents::Desk;
use crate::expect::{expect, poll, until_it_passes};
use crate::folders::{Data, mock};
use crate::locator::{Find, Role, pattern};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[(
    "a sign-in shows what its program printed, once and in order, and takes keys and a paste",
    shows_and_takes,
)]);

/// Signs in as the mock does, but only once it reads an exclamation mark.
const AGENT: &str = r"#!/usr/bin/env node
const fs = require('node:fs');
if (process.argv[2] === 'auth' && process.argv[3] === 'login') {
  let isFirst = true;
  process.stdin.setRawMode(true);
  process.stdout.write('FIRST-LINE\r\nSECOND-LINE\r\n');
  process.stdin.on('data', (typed) => {
    fs.appendFileSync(__READ__, typed);
    if (isFirst) process.stdout.write('LIVE-LINE\r\n');
    isFirst = false;
    if (String(typed).includes('!')) require(__MOCK__);
  });
} else {
  require(__MOCK__);
}
";

/// Writes the agent, which adds all that it reads to the file `read`.
fn write_agent(agent: &Path, read: &Path) {
    let text = AGENT
        .replace("__READ__", &json!(read).to_string())
        .replace("__MOCK__", &json!(mock("mock-claude")).to_string());
    fs::write(agent, text).expect("an agent that waits");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(agent, fs::Permissions::from_mode(0o755))
            .expect("a program that may run");
    }
}

/// Lets the page read and write the clipboard without a question.
fn allow_clipboard(page: &Page) {
    let about = page.send("Target.getTargetInfo", json!({}));
    page.send(
        "Browser.grantPermissions",
        json!({
            "browserContextId": about["targetInfo"]["browserContextId"],
            "permissions": ["clipboardReadWrite", "clipboardSanitizedWrite"],
        }),
    );
}

/// Keeps each question of the page to the core that has a row of the terminal in it.
fn keep_what_is_copied(page: &Page) {
    page.evaluate(
        "() => {
          const kept = [];
          window.copiedRows = kept;
          const send = WebSocket.prototype.send;
          WebSocket.prototype.send = function keep(data) {
            if (typeof data === 'string' && data.includes('-LINE')) kept.push(data);
            send.call(this, data);
          };
        }",
    );
}

/// Selects the upper rows of the terminal, copies them, and gives the rows that the page handed to the core.
#[track_caller]
fn copy_what_is_shown(page: &Page) -> Vec<String> {
    let place = page.get_by_test_id("account-login-terminal").bounding_box();
    page.evaluate("() => { window.copiedRows.length = 0; }");
    page.mouse_move(place.x + 3.0, place.y + 8.0);
    page.mouse_down();
    page.mouse_move_in(place.x + place.width - 40.0, place.y + 150.0, 8);
    page.mouse_up();
    page.press("Control+c");
    page.read(
        "() => window.copiedRows.join().match(/FIRST-LINE|SECOND-LINE|LIVE-LINE/g) ?? []",
        Value::Null,
    )
}

fn shows_and_takes() {
    let name = "sign-in-terminal";
    let data = Data::new(name);
    // The program gives this home to Claude, and somebody is signed in there.
    let home = data.path().join("claude-home");
    fs::create_dir_all(&home).expect("a home for Claude");
    let account = json!({ "email": "default@example.com" });
    fs::write(home.join(".mock-auth.json"), account.to_string()).expect("an account");
    let file = data.path().join("read.txt");
    fs::write(&file, "").expect("a file for what the agent reads");
    let agent = data.path().join("claude.js");
    write_agent(&agent, &file);
    let settings = json!({
        "agent": { "cliPaths": { "claude": agent } },
        "git": { "worktreesEnabled": false },
    });
    let read = || fs::read_to_string(&file).expect("what the agent has read");
    let desk = Desk::open(data, name, &settings, &[]);
    let page = &desk.page;
    allow_clipboard(page);

    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-tab-list")
        .get_by_role(&Role::exactly("button", "Accounts"))
        .click();
    let names = page
        .get_by_test_id("settings-card-accounts-claude")
        .get_by_test_id("account-name");
    expect(&names).to_have_texts(&["default@example.com"]);
    page.get_by_test_id("accounts-add-claude").click();
    let dialog = page.get_by_test_id("account-login-dialog");
    expect(&dialog.get_by_test_id("account-login-terminal")).to_be_visible();

    // The dialog opened for this sign-in, so its terminal has the keyboard with no click.
    until_it_passes(15_000, || {
        page.type_text("a");
        assert!(read().contains('a'));
    });

    // Not before the project is made, which loads the page again.
    keep_what_is_copied(page);
    until_it_passes(15_000, || {
        assert_eq!(
            copy_what_is_shown(page),
            ["FIRST-LINE", "SECOND-LINE", "LIVE-LINE"]
        );
    });

    page.evaluate("() => navigator.clipboard.writeText('a pasted code\\nof two lines')");
    page.press("Control+v");
    // A terminal gives the end of a line as the Enter key does.
    poll(read).until(|text| text.contains("a pasted code\rof two lines"));
    // Neither Ctrl+C with a selection nor Ctrl+V reaches the program as a control byte.
    assert!(!read().contains(['\u{3}', '\u{16}']));

    page.type_text("!");
    expect(&dialog).to_have_count(0);
    expect(&names).to_have_count(2);
    expect(&names.first()).to_have_text("default@example.com");
    expect(&names.last()).to_have_text(pattern(r"^dev-.+@example\.com$", ""));
}

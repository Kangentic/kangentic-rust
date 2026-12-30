//! The shell beside a Command Terminal: its button and its keys start one that belongs to the terminal, and it takes turns with the
//! Browser. What the shell does besides is looked at in the window of a task.
use serde_json::Value;

use super::command_terminal_rail::{WIDE, WITH_BROWSER, launch_project};
use crate::expect::expect;
use crate::locator::Find;
use crate::page::Open;
use crate::runner::File;
use crate::steps::set_timeout;
use crate::terminal::open_command_terminal;

pub const FILE: File = File::free(&[(
    "the shell pill and its shortcut show the terminal's own shell beside it",
    shell_beside_the_terminal,
)]);

fn shell_beside_the_terminal() {
    set_timeout(60_000);
    // So wide that the header never puts its buttons into the menu.
    let how = Open {
        size: Some(WIDE),
        ..Open::default()
    };
    let page = launch_project(&how, &[WITH_BROWSER]);
    open_command_terminal(&page);
    let window = page.get_by_test_id("command-terminal-window");
    expect(&window).timeout(10_000).to_be_visible();
    let place = page.get_by_test_id("command-bar-shell-slot");
    let shell = place.get_by_test_id("shell-pane");
    let button = page.get_by_test_id("command-bar-shell-toggle");
    let browser = page.get_by_test_id("command-bar-browser-slot");

    // Nothing starts before somebody asks for it.
    expect(&place).to_have_count(0);
    button.click();
    expect(&shell).to_be_visible();
    let owner: Value = page.evaluate_with(
        "(shell) => {
          const sessions = window.__zustandStores.session.getState().sessions;
          return sessions.find((session) => session.id === shell)?.shellFor?.kind ?? null;
        }",
        shell.get_attribute("data-session-id"),
    );
    assert_eq!(owner, "command-terminal");

    // The Browser and the shell have one place between them.
    page.get_by_test_id("command-bar-browser-toggle").click();
    expect(&browser).to_be_visible();
    expect(&place).to_have_count(0);
    button.click();
    expect(&shell).to_be_visible();
    expect(&browser).to_have_count(0);

    // Expanded, the shell has the room of the terminal too, and gives it back.
    let agent = window.get_by_test_id("command-bar-terminal-slot");
    expect(&agent).to_have_count(1);
    shell.get_by_test_id("shell-expand").click();
    expect(&agent).to_have_count(0);
    expect(&shell).to_be_visible();
    shell.get_by_test_id("shell-collapse").click();
    expect(&agent).to_have_count(1);
    expect(&shell).to_be_visible();

    page.press("ControlOrMeta+Shift+T");
    expect(&place).to_have_count(0);
    page.press("ControlOrMeta+Shift+T");
    expect(&shell).to_be_visible();
}

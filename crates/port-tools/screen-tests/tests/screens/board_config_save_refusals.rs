//! A `kangentic.json` that cannot be read, such as one with the marks of a merge conflict, is never written over. Without these the
//! user does not hear that a change was not saved, or reads the warning of another project.
use serde_json::json;

use crate::app::{
    create_project, launch_page, launch_seeded, open_settings, run_id, settle_frames,
};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "kangentic.json save refusals reach the user > a refused shortcut save raises an error toast",
        shortcut_refused,
    ),
    (
        "kangentic.json save refusals reach the user > a refused base branch save raises an error toast",
        base_branch_refused,
    ),
    (
        "open-time config warnings > the onWarnings push shows in the banner for the current project and is ignored for another",
        pushed_warning,
    ),
    (
        "project switch and the warning banner > switching projects clears the outgoing banner before the incoming fetch resolves",
        switch_clears,
    ),
]);

const REFUSAL: &str = "kangentic.json could not be read, so this change was not saved to it. Fix the file and try again.";
const WARNING: &str =
    "kangentic.json could not be read, so board edits are not saved to it until it is fixed.";

#[track_caller]
fn open_settings_tab(page: &Page, name: &str) {
    open_settings(page);
    page.get_by_role(&Role::exactly("button", name)).click();
}

fn toast(page: &Page, title: &str) -> Locator {
    page.get_by_test_id("toast").having_text(title)
}

fn banner(page: &Page) -> Locator {
    page.locator("text=kangentic.json could not be read")
}

#[track_caller]
fn current_project(page: &Page) -> String {
    page.read(
        "() => {
          const { currentProject } = window.__zustandStores.project.getState();
          if (!currentProject) throw new Error('no project is open');
          return currentProject.id;
        }",
        (),
    )
}

/// Sends a warning to the page as the core does.
#[track_caller]
fn push_warning(page: &Page, project: &str) {
    page.evaluate_with(
        "({ project, warnings }) => {
          for (const listener of [...window.__warningsPushListeners]) listener(project, warnings);
        }",
        json!({ "project": project, "warnings": [WARNING] }),
    );
}

fn shortcut_refused() {
    let page = launch_page();
    create_project(&page, &format!("ShortcutRefusal {}", run_id()));
    page.evaluate_with(
        "(refusal) => {
          window.__setShortcutsAttempts = 0;
          window.electronAPI.boardConfig.setShortcuts = async () => {
            window.__setShortcutsAttempts += 1;
            throw new Error(refusal);
          };
        }",
        REFUSAL,
    );

    open_settings_tab(&page, "Shortcuts");
    page.get_by_test_id("add-shortcut").click();
    // It is saved once it has a label and a command.
    page.get_by_test_id("shortcut-label").fill("Open editor");
    let command = page.get_by_test_id("shortcut-command");
    command.fill("code .");
    command.press("Enter");

    let toast = toast(&page, "Couldn't save shortcuts");
    expect(&toast).to_be_visible();
    // The sentence of the core as it is, with nothing before it.
    expect(&toast.get_by_test_id("toast-body")).to_have_text(REFUSAL);

    let attempts: u32 = page.read("() => window.__setShortcutsAttempts", ());
    assert!(attempts > 0, "the notice came from something else");
}

fn base_branch_refused() {
    let page = launch_page();
    create_project(&page, &format!("BaseBranchRefusal {}", run_id()));
    page.evaluate_with(
        "(refusal) => {
          window.__setDefaultBaseBranchCalls = [];
          window.electronAPI.boardConfig.setDefaultBaseBranch = async (branch) => {
            window.__setDefaultBaseBranchCalls.push(branch);
            throw new Error(refusal);
          };
        }",
        REFUSAL,
    );

    open_settings_tab(&page, "Git");
    page.get_by_test_id("branch-picker-input").click();
    let dropdown = page.get_by_test_id("branch-picker-dropdown");
    expect(&dropdown).timeout(3_000).to_be_visible();
    dropdown
        .get_by_role(&Role::exactly("button", "develop"))
        .click();

    let toast = toast(&page, "Couldn't save base branch");
    expect(&toast).to_be_visible();
    expect(&toast.get_by_test_id("toast-body")).to_have_text(REFUSAL);

    let calls = page.evaluate("() => window.__setDefaultBaseBranchCalls");
    assert_eq!(calls, json!(["develop"]));
}

fn pushed_warning() {
    let page = launch_seeded(include_str!("seeds/board_config_save_refusals.js"));
    create_project(&page, &format!("WarningsPush {}", run_id()));
    let project = current_project(&page);
    poll(|| page.read::<usize>("() => window.__warningsPushListeners.length", ()))
        .until(|count| *count > 0);

    // One for another project changes nothing, also not after the page has drawn again.
    push_warning(&page, "proj-not-the-current-one");
    settle_frames(&page, 2);
    expect(&banner(&page)).to_have_count(0);

    // The same one for this project also shows that the page was listening before.
    push_warning(&page, &project);
    expect(&banner(&page)).to_be_visible();
}

fn switch_clears() {
    let page = launch_page();
    page.evaluate_with(
        "(warning) => { window.__mockLastConfigWarnings = [warning]; }",
        WARNING,
    );
    create_project(&page, &format!("WarnProjectA {}", run_id()));
    expect(&banner(&page)).to_be_visible();
    let first = current_project(&page);

    // The next project never gets an answer to its question for warnings. So only the switch itself can take the banner away.
    page.evaluate(
        "() => {
          window.__lastWarningsFetchIds = [];
          window.electronAPI.boardConfig.getLastWarnings = (projectId) => {
            window.__lastWarningsFetchIds.push(projectId);
            return new Promise(() => {});
          };
        }",
    );
    create_project(&page, &format!("WarnProjectB {}", run_id()));
    let second = current_project(&page);
    assert_ne!(second, first, "the second project did not open");

    poll(|| page.read::<Vec<String>>("() => window.__lastWarningsFetchIds", ()))
        .until(|asked| asked.contains(&second));
    expect(&banner(&page)).to_be_hidden();
}

//! The base of a new task: a branch from the list, or a branch, tag or commit that the user types and git checks. Without these a
//! late answer about an older text can become the base, git's refusal can look like an empty list, or Escape can close the form.
//!
//! Each case on the shared page types a ref that no other one types, because the picker keeps the answer for each ref.
use std::rc::Rc;

use crate::app::{create_project, launch_page, run_id};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::steps::and_then_always;

pub const FILE: File = File::sharing(&[
    (
        "a typed tag offers a Use row, Enter takes it, and the segment draws it as a tag",
        typed_tag,
    ),
    (
        "a ref that names nothing shows git's own error inline, keeps the menu open and the base unchanged",
        unknown_ref,
    ),
    (
        "a typed commit reads as its short SHA, with the whole SHA in the tip",
        typed_commit,
    ),
    (
        "local-only branches follow origin's, marked local, and an exact name needs no Use row",
        local_branch,
    ),
    (
        "a typed-ref answer that lands after the query was edited does not take the base",
        answer_after_an_edit,
    ),
    (
        "a typed-ref answer that lands after Escape closed the menu does not take the base",
        answer_after_escape,
    ),
    (
        "the Use row asks main with fetchTag, and the segment then reads the answer without asking again",
        asks_once,
    ),
    (
        "a miss worded by main shows our text, a leading dash shows the option text, and the Enter hint stays",
        misses_in_our_words,
    ),
    (
        "a commit base in the project folder with no branch name shows the commit error and holds Create",
        commit_in_the_project_folder,
    ),
    (
        "a custom branch name that is a local-only listed branch reads as checked out, not created",
        custom_name_that_exists,
    ),
    (
        "the Settings > Git default base picker takes branches only: no Use row, and Enter does nothing",
        settings_take_branches_only,
    ),
    (
        "a branch list git refused shows git's own refusal in place of the empty list",
        refused_list,
    ),
    (
        "a branch list that failed for another reason keeps the empty list and shows no refusal",
        failed_list,
    ),
    (
        "a picker reopened after a refusal shows the branches once git answers",
        reopened_after_a_refusal,
    ),
    (
        "a tag base in the project folder with no branch name holds Create until a branch is named",
        tag_in_the_project_folder,
    ),
]);

/// A branch that only this computer has.
const LOCAL_BRANCH: &str = "wip/cache-spike";

/// A project whose git knows some tags, and one local branch.
#[track_caller]
fn page_with_refs() -> Page {
    let page = launch_page();
    // Before the first look at the branches, because the picker keeps their list for 15 seconds.
    page.evaluate_with(
        "(localBranch) => {
          const tag = { kind: 'tag', sha: 'b'.repeat(40) };
          window.__mockGitRefs = {
            'v2.4.0': tag,
            'v3.0.0': tag,
            'v9.9.9': { error: 'fatal: Needed a single revision' },
            'v4.0.0': tag,
            'v4.1.0': tag,
            'v5.0.0': tag,
            'main~1': { reason: 'not-a-base', error: \"'main~1' is not a branch, tag or commit SHA.\" },
          };
          window.__mockGitLocalBranches = [localBranch];
        }",
        LOCAL_BRANCH,
    );
    create_project(&page, &format!("Base Ref Picker {}", run_id()));
    page
}

/// The shared page, with the form for a new task open.
#[track_caller]
fn open_new_task() -> Rc<Page> {
    let page = shared(page_with_refs);
    click_add_task(&page);
    title(&page).wait_visible(15_000);
    page
}

#[track_caller]
fn click_add_task(page: &Page) {
    page.locator(r#"[data-swimlane-name="To Do"]"#)
        .locator("text=Add task")
        .click();
}

#[track_caller]
fn close_form(page: &Page) {
    page.press("Escape");
    title(page).wait_hidden(2_000);
}

/// A form with a title asks before it goes.
#[track_caller]
fn discard_form(page: &Page) {
    page.press("Escape");
    page.get_by_role(&Role::named("button", "Discard")).click();
    title(page).wait_hidden(2_000);
}

#[track_caller]
fn open_picker_and_type(page: &Page, text: &str) {
    segment(page).click();
    expect(&search(page)).to_have_attribute("placeholder", "Search, or type a tag or commit");
    // This branch of the project is there once the list has loaded.
    expect(&branch(page, "develop")).to_be_visible();
    search(page).fill(text);
}

fn title(page: &Page) -> Locator {
    page.locator(r#"input[placeholder="Task title"]"#)
}

/// The part of the form that shows the base and opens the picker.
fn segment(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-chip")
}

fn menu(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-dropdown")
}

fn search(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-search")
}

fn branch(page: &Page, name: &str) -> Locator {
    menu(page).locator("button").having_text(name)
}

/// The row that takes what was typed.
fn use_row(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-use-typed")
}

fn ref_error(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-ref-error")
}

fn list_error(page: &Page) -> Locator {
    page.get_by_test_id("branch-picker-list-error")
}

fn branch_name(page: &Page) -> Locator {
    page.get_by_test_id("custom-branch-name-input")
}

fn create_button(page: &Page) -> Locator {
    page.locator(r#"button[type="submit"]"#)
}

/// The branch row and the sentence below it.
fn branch_hint(page: &Page) -> Locator {
    page.get_by_test_id("task-branch-row").locator("..")
}

fn typed_tag() {
    let page = open_new_task();
    open_picker_and_type(&page, "v2.4.0");
    expect(&use_row(&page)).to_contain_text("Use v2.4.0");
    page.press("Enter");

    expect(&menu(&page)).to_be_hidden();
    expect(&segment(&page)).to_contain_text("v2.4.0");
    expect(&segment(&page)).to_have_attribute("data-base-kind", "tag");
    expect(&branch_hint(&page)).to_contain_text("created from v2.4.0");
    close_form(&page);
}

fn unknown_ref() {
    let page = open_new_task();
    open_picker_and_type(&page, "v9.9.9");
    use_row(&page).click();
    expect(&ref_error(&page)).to_have_text("fatal: Needed a single revision");
    expect(&menu(&page)).to_be_visible();
    expect(&segment(&page)).to_contain_text("main");

    // Another text takes the error away.
    search(&page).fill("v9.9");
    expect(&ref_error(&page)).to_be_hidden();

    // Escape closes the menu, and not the form below it.
    page.press("Escape");
    expect(&menu(&page)).to_be_hidden();
    // A form that closed too would still be there while it fades.
    let_any_close_finish(&page);
    expect(&title(&page)).to_be_visible();
    close_form(&page);
}

fn typed_commit() {
    let page = open_new_task();
    open_picker_and_type(&page, "3f9c2a1e8b04d7c6a5f1e2d3c4b5a69788d0e1f2");
    page.press("Enter");

    expect(&segment(&page)).to_have_attribute("data-base-kind", "commit");
    expect(&segment(&page)).to_have_text("3f9c2a1");
    expect(&segment(&page))
        .to_have_accessible_description("Base commit: 3f9c2a1e8b04d7c6a5f1e2d3c4b5a69788d0e1f2");
    close_form(&page);
}

fn local_branch() {
    let page = open_new_task();
    open_picker_and_type(&page, LOCAL_BRANCH);
    let mark = branch(&page, LOCAL_BRANCH).get_by_test_id("branch-picker-local");
    expect(&mark).to_have_text("local");
    expect(&use_row(&page)).to_have_count(0);

    page.press("Enter");
    expect(&segment(&page)).to_contain_text(LOCAL_BRANCH);
    close_form(&page);
}

/// Runs a part of a case while each check of a typed ref waits for `release_checks`. What the page only looks up goes through.
#[track_caller]
fn while_checks_wait(page: &Page, part: impl FnOnce()) {
    page.evaluate(
        "() => {
          const { git } = window.electronAPI;
          const original = git.resolveRef.bind(git);
          window.__heldReleases = [];
          window.__restoreResolveRef = () => { git.resolveRef = original; };
          git.resolveRef = (ref, projectId, options) => {
            if (!options?.fetchTag) return original(ref, projectId, options);
            return new Promise((resolve) => {
              window.__heldReleases.push(async () => { resolve(await original(ref, projectId, options)); });
            });
          };
        }",
    );
    and_then_always(part, || {
        page.evaluate("() => { window.__restoreResolveRef(); }");
    });
}

#[track_caller]
fn expect_one_waiting_check(page: &Page) {
    poll(|| page.evaluate("() => window.__heldReleases.length")).to_be(1);
}

#[track_caller]
fn release_checks(page: &Page) {
    page.evaluate(
        "async () => {
          await Promise.all(window.__heldReleases.splice(0).map((release) => release()));
          // The picker goes on with the answer before anybody looks.
          await new Promise((resolve) => setTimeout(resolve, 0));
        }",
    );
}

/// The base is still the one the form began with.
#[track_caller]
fn expect_base_unchanged(page: &Page) {
    expect(&segment(page)).to_have_text("main");
    expect(&segment(page)).to_have_attribute("data-base-kind", "branch");
}

fn answer_after_an_edit() {
    let page = open_new_task();
    while_checks_wait(&page, || {
        open_picker_and_type(&page, "v4.0.0");
        page.press("Enter");
        expect(&use_row(&page)).to_contain_text("Checking");
        expect_one_waiting_check(&page);

        search(&page).fill("v4.0");
        release_checks(&page);
        // A base that was taken would close the menu.
        expect(&menu(&page)).to_be_visible();
        expect_base_unchanged(&page);
    });
    // The first Escape closes the menu, the second one the form.
    page.press("Escape");
    expect(&menu(&page)).to_be_hidden();
    close_form(&page);
}

fn answer_after_escape() {
    let page = open_new_task();
    while_checks_wait(&page, || {
        open_picker_and_type(&page, "v4.1.0");
        page.press("Enter");
        expect_one_waiting_check(&page);

        page.press("Escape");
        expect(&menu(&page)).to_be_hidden();
        // The form is still there, and not on its way out.
        let_any_close_finish(&page);
        release_checks(&page);
        expect_base_unchanged(&page);
    });
    close_form(&page);
}

fn asks_once() {
    let page = open_new_task();
    page.evaluate("() => { window.__mockGitResolveRefCalls = []; }");
    open_picker_and_type(&page, "v5.0.0");
    page.press("Enter");
    expect(&segment(&page)).to_have_attribute("data-base-kind", "tag");

    // Only the Use row may fetch. The segment looks the answer up where it is kept.
    let fetches: Vec<bool> = page.read(
        "() => (window.__mockGitResolveRefCalls ?? [])
          .filter((call) => call.ref === 'v5.0.0').map((call) => call.fetchTag)",
        (),
    );
    assert_eq!(fetches, [true]);
    close_form(&page);
}

fn misses_in_our_words() {
    let page = open_new_task();
    open_picker_and_type(&page, "main~1");
    page.press("Enter");
    expect(&ref_error(&page)).to_have_text("Not a branch, tag or commit SHA");
    let key_hint = use_row(&page).get_by_text_exactly("Enter");
    expect(&key_hint).to_be_visible();

    search(&page).fill("-x");
    page.press("Enter");
    expect(&ref_error(&page)).to_have_text("Starts with a dash, so git would read it as an option");
    expect(&key_hint).to_be_visible();

    page.press("Escape");
    close_form(&page);
}

/// In the project folder a task needs a branch, and neither a tag nor a commit is one.
#[track_caller]
fn expect_a_branch_is_asked_for(page: &Page, error: &str, name: &str) {
    expect(&page.get_by_text(error)).to_be_visible();
    expect(&create_button(page)).to_be_disabled();
    branch_name(page).fill(name);
    expect(&page.get_by_text(error)).to_be_hidden();
    expect(&create_button(page)).to_be_enabled();
}

fn commit_in_the_project_folder() {
    let page = open_new_task();
    title(&page).fill("Bisect the flaky export");
    open_picker_and_type(&page, "c0ffee1234567");
    page.press("Enter");
    expect(&segment(&page)).to_have_attribute("data-base-kind", "commit");
    page.get_by_test_id("worktree-option-project").click();
    expect_a_branch_is_asked_for(
        &page,
        "Name a branch to start from a commit in the project folder",
        "bisect/export",
    );
    discard_form(&page);
}

fn custom_name_that_exists() {
    let page = open_new_task();
    branch_name(&page).fill(LOCAL_BRANCH);
    expect(&branch_hint(&page)).to_contain_text("exists and will be checked out");
    expect(&branch_hint(&page))
        .not()
        .to_contain_text("will be created");

    branch_name(&page).fill("wip/not-a-real-branch");
    expect(&branch_hint(&page)).to_contain_text("will be created from");
    discard_form(&page);
}

fn settings_take_branches_only() {
    let page = launch_page();
    create_project(&page, &format!("Base Ref Settings {}", run_id()));
    page.get_by_test_id("settings-button").click();
    page.get_by_role(&Role::exactly("button", "Git")).click();

    let trigger = page.get_by_test_id("branch-picker-input");
    trigger.click();
    expect(&search(&page)).to_have_attribute("placeholder", "Search branches...");
    expect(&branch(&page, "develop")).to_be_visible();

    let before = trigger.text_content();
    search(&page).fill("deadbeef1");
    expect(&use_row(&page)).to_have_count(0);
    search(&page).press("Enter");

    // Nothing was taken and nothing was asked: the menu is still open over the same setting.
    expect(&menu(&page)).to_be_visible();
    expect(&trigger).to_have_text(&before);
    let asked: Vec<String> = page.read(
        "() => (window.__mockGitResolveRefCalls ?? []).map((call) => call.ref)",
        (),
    );
    assert!(
        !asked.iter().any(|asked| asked == "deadbeef1"),
        "git was asked for {asked:?}"
    );
}

/// From here on git answers the question for the list with this error.
#[track_caller]
fn fail_list(page: &Page, error: &str) {
    page.evaluate_with(
        "(error) => {
          const { git } = window.electronAPI;
          const original = git.listBranches;
          window.__restoreListBranches ??= () => { git.listBranches = original; };
          git.listBranches = async () => {
            throw new Error(`Error invoking remote method 'git:listBranches': ${error}`);
          };
        }",
        error,
    );
}

/// A page of its own, because the shared one has kept a list of branches. Its git answers a question for that list with this error,
/// in the form in which the core's errors reach a page. The form for a new task is open, and the picker in it.
#[track_caller]
fn open_with_failing_list(project: &str, error: &str) -> Page {
    let page = launch_page();
    fail_list(&page, error);
    create_project(&page, &format!("{project} {}", run_id()));
    click_add_task(&page);
    segment(&page).click();
    page
}

/// Git refuses a folder that belongs to somebody else, and says how to allow it.
fn refused_list() {
    let refusal = [
        "fatal: detected dubious ownership in repository at '//wsl.localhost/Ubuntu/home/dev/project'",
        "To add an exception for this directory, call:",
        "",
        "\tgit config --global --add safe.directory '%(prefix)///wsl.localhost/Ubuntu/home/dev/project'",
    ]
    .join("\n");
    let page = open_with_failing_list("Base Ref Refused", &format!("RefusalError: {refusal}"));

    expect(&list_error(&page)).to_be_visible();
    // As git wrote it, with the command on a line of its own, and nothing in front of it.
    assert_eq!(list_error(&page).text_content(), refusal);
    expect(&page.get_by_text("No branches found")).to_have_count(0);

    // Other words of git, and words that nothing in the app knows. A refusal is not kept, so the picker asks again.
    for words in [
        "You have not agreed to the Xcode license agreements. Please run 'sudo xcodebuild -license' from within a \
         Terminal window to review and agree to the Xcode and Apple SDKs license.",
        "xcrun: the developer tools answered something else",
    ] {
        fail_list(&page, &format!("RefusalError: {words}"));
        segment(&page).click();
        expect(&list_error(&page)).to_have_count(0);
        segment(&page).click();
        expect(&list_error(&page)).to_have_text(words);
    }
}

/// Only a refusal has words for the user. Any other error leaves the list empty, so that no raw one shows.
fn failed_list() {
    let page = open_with_failing_list("Base Ref Failed", "Error: boom");
    expect(&page.get_by_text("No branches found")).to_be_visible();
    expect(&list_error(&page)).to_have_count(0);
}

/// A refusal is not kept, so the picker asks again the next time it opens.
fn reopened_after_a_refusal() {
    let page = open_with_failing_list(
        "Base Ref Reopen",
        "RefusalError: fatal: detected dubious ownership in repository at '/mock/repo'",
    );
    expect(&list_error(&page)).to_be_visible();

    // The menu closes and the form stays.
    segment(&page).click();
    expect(&menu(&page)).to_be_hidden();
    page.evaluate("() => { window.__restoreListBranches(); }");
    segment(&page).click();

    expect(&branch(&page, "develop")).to_be_visible();
    expect(&list_error(&page)).to_have_count(0);
}

fn tag_in_the_project_folder() {
    let page = open_new_task();
    title(&page).fill("Reproduce the export crash");
    open_picker_and_type(&page, "v3.0.0");
    page.press("Enter");
    page.get_by_test_id("worktree-option-project").click();
    expect_a_branch_is_asked_for(
        &page,
        "Name a branch to start from a tag in the project folder",
        "hotfix/export-crash",
    );
    discard_form(&page);
}

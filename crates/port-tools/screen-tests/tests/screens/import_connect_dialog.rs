//! The dialog that signs in to a provider of Import Tasks, and the way back from each step. The dialog belongs to the provider it opened
//! for: it takes the list below it out of reach, and it opens neither for the next choice nor for an answer that comes late.
use serde_json::{Value, json};

use super::import_sources::{launch_project, popover, put, show_sources};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "Import sources Connect dialog > an open Connect dialog takes the popover out of reach, and cancelling it leaves no dialog for the next pick",
        out_of_reach,
    ),
    (
        "Import sources Connect dialog > GitLab with no sign-in saved opens Connect on pick, and a later pick opens no dialog",
        opens_on_pick,
    ),
    (
        "Import sources Connect dialog > signing in to GitLab from the pick goes on to its form",
        signs_in_on_pick,
    ),
    (
        "A sign-in check that answers late > a not-connected answer for a provider the user left opens no dialog over the next step",
        late_not_connected,
    ),
    (
        "A sign-in check that answers late > a connected answer for a provider the user left does not replace the step they picked since",
        late_connected,
    ),
    (
        "A sign-in check that answers late > a sign-in check that fails for jira opens its Connect dialog",
        failed_check_of_jira,
    ),
    (
        "A sign-in check that answers late > a sign-in check that fails for gitlab opens its Connect dialog",
        failed_check_of_gitlab,
    ),
    (
        "The way back from each Import sources step > the Linear team picker returns to the provider list from its Back row and from Escape",
        back_from_linear,
    ),
    (
        "The way back from each Import sources step > every step ends in one Back row that does what Escape does, and the Import Tasks button closes to the saved list",
        back_rows,
    ),
]);

/// The list of providers, and the steps after it.
struct AddSource {
    page: Page,
}

impl AddSource {
    /// `presets` are the sign-ins that the mock has.
    #[track_caller]
    fn open(name: &str, presets: &Value) -> Self {
        Self::open_after(name, presets, |_| {})
    }

    /// The same, after something else is done to the page.
    #[track_caller]
    fn open_after(name: &str, presets: &Value, prepare: impl FnOnce(&Page)) -> Self {
        let page = launch_project(name);
        put(&page, presets);
        prepare(&page);
        show_sources(&page);
        let add = Self { page };
        add.saved_list().click();
        expect(&add.provider("github")).to_be_visible();
        add
    }

    /// The button that goes from the saved sources to the providers. It is there only beside the saved ones.
    fn saved_list(&self) -> Locator {
        self.page.get_by_test_id("add-import-source-btn")
    }

    fn provider(&self, name: &str) -> Locator {
        self.page.get_by_test_id(&format!("import-provider-{name}"))
    }

    fn form(&self) -> Locator {
        self.page.get_by_test_id("import-source-form")
    }

    fn link(&self) -> Locator {
        self.page.get_by_test_id("import-source-url-input")
    }

    fn gitlab_dialog(&self) -> Locator {
        self.page.get_by_test_id("gitlab-connect-dialog")
    }

    fn linear_dialog(&self) -> Locator {
        self.page.get_by_test_id("linear-setup-dialog")
    }

    /// The teams of Linear, which come right away for somebody who is signed in.
    fn linear_teams(&self) -> Locator {
        self.page.get_by_test_id("linear-team-picker")
    }

    fn back(&self) -> Locator {
        popover(&self.page).get_by_test_id("import-submenu-back-btn")
    }

    fn header(&self) -> Locator {
        popover(&self.page).get_by_test_id("import-submenu-header")
    }

    /// Lets the held check of GitLab's sign-in answer.
    #[track_caller]
    fn release_check(&self) {
        poll(|| self.page.evaluate("() => typeof window.__releaseCheck")).to_be("function");
        self.page.evaluate("() => { window.__releaseCheck(); }");
    }
}

fn signed_in_to_gitlab() -> Value {
    json!({ "servers": { "gitlab.com": { "account": "dana" } } })
}

fn signed_in_to_linear() -> Value {
    json!({ "state": { "connected": true, "kind": "api-key", "userName": "Dev" } })
}

/// Has the check of GitLab's sign-in wait for `release_check`.
#[track_caller]
fn hold_check(page: &Page) {
    page.evaluate(
        "() => {
          window.__mockGitLabAuthStatusHook = () => (
            new Promise((resolve) => { window.__releaseCheck = resolve; })
          );
        }",
    );
}

fn out_of_reach() {
    let add = AddSource::open(
        "import-connect-inert",
        &json!({
            "__mockTrelloPreset": { "signInAvailable": true },
            "__mockGitLabPreset": signed_in_to_gitlab(),
        }),
    );
    let trello = add.page.get_by_test_id("trello-setup-dialog");
    add.provider("trello").click();
    expect(&trello).to_be_visible();
    // The list lies over the dialog's backdrop, so without this a click would still reach its rows.
    expect(&popover(&add.page)).to_have_some_attribute("inert");

    add.page.get_by_test_id("trello-setup-cancel-btn").click();
    expect(&trello).to_have_count(0);
    expect(&popover(&add.page))
        .not()
        .to_have_some_attribute("inert");

    // GitLab has a sign-in, so its form comes without a dialog.
    add.provider("gitlab").click();
    expect(&add.link()).to_be_visible();
    expect(&add.gitlab_dialog()).to_have_count(0);
    expect(&trello).to_have_count(0);
}

fn opens_on_pick() {
    let add = AddSource::open(
        "import-connect-on-pick",
        &json!({
            "__mockGitLabPreset": { "signInAvailable": true },
            "__mockLinearPreset": signed_in_to_linear(),
        }),
    );
    let dialog = add.gitlab_dialog();
    add.provider("gitlab").click();
    expect(&dialog).to_be_visible();
    expect(&add.form()).to_have_count(0);
    dialog.get_by_role(&Role::named("button", "Cancel")).click();
    expect(&dialog).to_have_count(0);
    expect(&add.provider("gitlab")).to_be_visible();

    // Another step, back, and then a provider that needs a sign-in and has it.
    add.provider("script").click();
    expect(&add.form()).to_be_visible();
    add.back().click();
    add.provider("linear").click();
    expect(&add.linear_teams()).to_be_visible();
    expect(&add.linear_dialog()).to_have_count(0);
    expect(&dialog).to_have_count(0);
}

fn signs_in_on_pick() {
    let add = AddSource::open(
        "import-connect-sign-in-on-pick",
        &json!({ "__mockGitLabPreset": {
            "signInAvailable": true,
            "signInResult": { "ok": true, "account": "dana" },
        } }),
    );
    let dialog = add.gitlab_dialog();
    add.provider("gitlab").click();
    expect(&dialog).to_be_visible();
    dialog.get_by_text("Sign in with GitLab").click();
    expect(&dialog).to_have_count(0);
    expect(&add.link()).to_be_visible();
}

fn late_not_connected() {
    let add = AddSource::open_after(
        "import-stale-pick-not-connected",
        &json!({ "__mockGitLabPreset": { "signInAvailable": true } }),
        hold_check,
    );
    add.provider("gitlab").click();
    // The user leaves while the check runs. Escape goes from the providers to the saved sources.
    add.page.press("Escape");
    expect(&add.saved_list()).to_be_visible();
    add.saved_list().click();
    add.provider("script").click();
    expect(&add.form()).to_be_visible();

    add.release_check();
    expect(&add.gitlab_dialog()).to_have_count(0);
    expect(&add.form()).to_be_visible();
}

fn late_connected() {
    let add = AddSource::open_after(
        "import-stale-pick-connected",
        &json!({
            "__mockGitLabPreset": signed_in_to_gitlab(),
            "__mockLinearPreset": signed_in_to_linear(),
        }),
        hold_check,
    );
    add.provider("gitlab").click();
    add.provider("linear").click();
    expect(&add.linear_teams()).to_be_visible();

    // GitLab is connected, so its form would come now if the user had stayed there.
    add.release_check();
    expect(&add.link()).to_have_count(0);
    expect(&add.gitlab_dialog()).to_have_count(0);
    expect(&add.linear_teams()).to_be_visible();
}

fn failed_check_of_jira() {
    failed_check(
        "jira",
        &json!({ "__mockJiraPreset": { "signInAvailable": true } }),
        "__mockJiraAuthStatusHook",
    );
}

fn failed_check_of_gitlab() {
    failed_check(
        "gitlab",
        &json!({ "__mockGitLabPreset": signed_in_to_gitlab() }),
        "__mockGitLabAuthStatusHook",
    );
}

/// When nobody can say whether there is a sign-in, the user is asked for one. `hook` is the mock's variable for the check.
#[track_caller]
fn failed_check(provider: &str, presets: &Value, hook: &str) {
    let name = format!("import-status-rejects-{provider}");
    let add = AddSource::open_after(&name, presets, |page| {
        page.evaluate_with(
            "(hook) => { window[hook] = () => Promise.reject(new Error('status check failed')); }",
            hook,
        );
    });
    add.provider(provider).click();
    let dialog = add
        .page
        .get_by_test_id(&format!("{provider}-connect-dialog"));
    expect(&dialog).to_be_visible();
    expect(&add.form()).to_have_count(0);
}

fn back_from_linear() {
    let add = AddSource::open(
        "import-linear-picker-back",
        &json!({ "__mockLinearPreset": signed_in_to_linear() }),
    );
    let teams = add.linear_teams();
    let expect_providers = || {
        expect(&teams).to_have_count(0);
        expect(&add.provider("linear")).to_be_visible();
        expect(&add.linear_dialog()).to_have_count(0);
    };
    add.provider("linear").click();
    expect(&teams).to_be_visible();
    expect(&teams.get_by_test_id("import-submenu-header")).to_have_text("Linear");
    add.back().click();
    expect_providers();

    add.provider("linear").click();
    expect(&teams).to_be_visible();
    add.page.press("Escape");
    expect_providers();
}

fn back_rows() {
    let add = AddSource::open("import-back-rows", &json!({}));
    let source_type = add.page.get_by_test_id("import-source-type-github_issues");
    let toolbar_button = add.page.get_by_test_id("import-sources-btn").first();
    expect(&add.back()).to_have_count(1);
    let cancel = popover(&add.page).get_by_role(&Role::named("button", "Cancel"));
    expect(&cancel).to_have_count(0);

    // Each step begins with the name of the provider and ends in one Back row.
    add.provider("github").click();
    expect(&add.header()).to_have_text("GitHub");
    expect(&add.back()).to_have_count(1);
    source_type.click();
    expect(&add.form()).to_be_visible();
    expect(&add.header()).to_have_text("GitHub Issues");
    expect(&add.back()).to_have_count(1);

    add.back().click();
    expect(&source_type).to_be_visible();
    add.page.press("Escape");
    expect(&add.provider("github")).to_be_visible();
    add.back().click();
    expect(&add.saved_list()).to_be_visible();

    // The list that was closed from inside a step opens at its beginning.
    add.saved_list().click();
    add.provider("script").click();
    expect(&add.form()).to_be_visible();
    toolbar_button.click();
    expect(&popover(&add.page)).to_have_count(0);
    toolbar_button.click();
    expect(&add.saved_list()).to_be_visible();
    expect(&add.form()).to_have_count(0);
}

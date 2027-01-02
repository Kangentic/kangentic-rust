//! Projects on another computer. Without these a typo makes a broken project, a host that is away reads as a missing folder, and
//! Remove or Clear data takes more than it says. Who never adds a host must see no new step.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, run_id, settle_frames};
use crate::board::let_any_close_finish;
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator, Role, pattern};
use crate::page::Page;
use crate::runner::{File, shared};
use crate::values::assert_matches;

pub const FILE: File = File::sharing(&[
    (
        "goes straight to the folder picker when no host exists",
        no_host,
    ),
    (
        "This computer in the chooser opens the folder picker",
        this_computer,
    ),
    (
        "lists This computer and each host with its state",
        chooser_rows,
    ),
    (
        "shows the reason in place when the folder is not on the host, and adds the project when it is",
        missing_folder,
    ),
    (
        "Add project in a group's menu puts the project on the host into that group",
        into_a_group,
    ),
    (
        "This computer, chosen from a group's menu, puts the project into that group",
        this_computer_into_a_group,
    ),
    (
        "Cancel while the project is created leaves it in the group that asked, and does not open it",
        cancel_while_it_creates,
    ),
    (
        "marks a remote project with its host, and warns above the board only while the host is down",
        host_mark_and_strip,
    ),
    (
        "Reconnect is off while it tries, so the host is asked once",
        one_reconnect,
    ),
    (
        "a press on the host mark still opens the project when the host drops before the release",
        press_while_it_drops,
    ),
    (
        "removing the host in Settings takes its projects out of the sidebar",
        remove_open_project,
    ),
    (
        "a remote project's Agent tab shows what the host has installed, and never says Not found for a host it could not ask",
        agents_of_the_host,
    ),
    (
        "a remote project's Agent tab has no model row for a CLI the host reports as missing",
        no_model_when_missing,
    ),
    (
        "a remote project's Agent tab has no model row for a CLI the host reports as unsupported",
        no_model_when_unsupported,
    ),
    (
        "removing a host hides its projects, and adding the same address again brings them back",
        same_address_again,
    ),
    (
        "a different address after Remove is a new host, and the hidden project stays hidden",
        other_address,
    ),
    (
        "Clear data lists the projects and their directories, deletes them, and the host stays with none",
        clear_data,
    ),
    (
        "Clear data raises one toast for each project folder that stayed on disk, naming it",
        folders_left,
    ),
    (
        "a host with no projects has no Clear data, and Cancel on the confirm deletes nothing",
        clear_data_cancelled,
    ),
    (
        "the Directory field > is named Directory, and its explanation is a tip on an info icon rather than a standing line",
        directory_name,
    ),
    (
        "the Directory field > suggests the folders of the directory typed so far, narrowed as you type, and a pick opens the next level",
        suggestions_by_mouse,
    ),
    (
        "the Directory field > moves through suggestions with the arrow keys, and Enter picks the highlighted one instead of adding",
        suggestions_by_keys,
    ),
    (
        "the Directory field > Escape closes the suggestions and leaves the dialog open, and the next one closes the dialog",
        suggestions_and_escape,
    ),
    (
        "the Directory field > drops a stale reason once the host is back, without the path being edited",
        stale_reason,
    ),
    (
        "the Directory field > says nothing when a half-typed path matches no directory",
        no_match,
    ),
    (
        "the Directory field > Browse lists the host's folders from home, goes down and back up by the breadcrumb, and Choose fills the field",
        browse,
    ),
    (
        "the Directory field > Cancel in Browse goes back to the form with the field as it was",
        browse_cancelled,
    ),
    (
        "Cancel while the host still checks the folder adds no project",
        cancel_while_it_checks,
    ),
    (
        "shows a host that cannot be reached as its own reason, never as a missing folder",
        host_away,
    ),
]);

/// Why a host is away when somebody else has it.
const HELD: &str = "This host is in use by another Kangentic installation (OTHER-PC).";

/// The page has a project of this computer, which stays when a case takes its host away.
#[track_caller]
fn page_with_a_project() -> Page {
    let page = launch_page();
    create_project(&page, &unique("Remote Add"));
    page
}

/// The page that the cases share, with no host on it and no dialog of the case before.
#[track_caller]
fn open() -> Page {
    let page = Page::clone(&shared(page_with_a_project));
    escape(&page);
    let dialogs = r#"[data-testid="add-project-chooser"], [data-testid="add-remote-project"]"#;
    expect(&page.locator(dialogs)).to_have_count(0);
    // Remove only hides the projects of a host, and the next case adds the same address. So its data goes first.
    page.evaluate(
        "async () => {
          for (const name of ['__mockSshHosts', '__mockSshFolders', '__mockSshDirectories', '__mockSshFolderError', '__mockHostAgents']) {
            delete window[name];
          }
          const { ssh } = window.electronAPI;
          for (const { host } of await ssh.listHosts()) {
            await ssh.clearHostData(host.id);
            await ssh.removeHost(host.id);
          }
          window.__mockSshForgetRemoved();
        }",
    );
    page
}

fn unique(name: &str) -> String {
    format!("{name}-{}", run_id())
}

/// Escape for the whole page, wherever the focus is.
#[track_caller]
fn escape(page: &Page) {
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        }",
    );
}

/// Sets how the mock answers from now on.
#[track_caller]
fn set_mock(page: &Page, name: &str, value: &Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

#[track_caller]
fn add_host(page: &Page) {
    page.evaluate(
        "async () => {
          await window.electronAPI.ssh.addHost({
            name: 'Build server',
            destination: 'dev@host.example.test',
            signIn: { method: 'config' },
            expectedFingerprint: 'SHA256:x',
          });
        }",
    );
    poll(|| -> usize {
        page.read(
            "async () => (await window.electronAPI.ssh.listHosts()).length",
            (),
        )
    })
    .until(|count| *count > 0);
}

/// Changes what is known of each host, and tells the page.
#[track_caller]
fn change_hosts(page: &Page, change: &Value) {
    page.evaluate_with(
        "async (change) => {
          const hosts = await window.electronAPI.ssh.listHosts();
          window.__mockSshHosts = hosts.map((status) => ({ ...status, ...change }));
          window.__mockFireSshHostsChanged();
        }",
        change,
    );
}

/// The folder of each project on this computer. A project on a host has one here too.
#[track_caller]
fn project_paths(page: &Page) -> Vec<String> {
    page.read(
        "async () => (await window.electronAPI.projects.list()).map((project) => project.path)",
        (),
    )
}

#[track_caller]
fn click_add_project(page: &Page) {
    page.get_by_test_id("sidebar-new-project-button").click();
}

fn chooser(page: &Page) -> Locator {
    page.get_by_test_id("add-project-chooser")
}

/// Chooses the host for a new project, which opens the form for its folder.
#[track_caller]
fn choose_host(page: &Page) -> Locator {
    click_add_project(page);
    page.get_by_test_id("add-project-host").click();
    page.get_by_test_id("add-remote-project")
}

fn folder(form: &Locator) -> Locator {
    form.get_by_test_id("add-remote-project-folder")
}

#[track_caller]
fn submit(form: &Locator) {
    form.get_by_test_id("add-remote-project-submit").click();
}

/// Adds a project on the host, and gives back its row in the sidebar.
#[track_caller]
fn add_on_host(page: &Page, name: &str) -> Locator {
    let form = choose_host(page);
    folder(&form).fill(&format!("/srv/{name}"));
    submit(&form);
    expect(&form).to_have_count(0);
    page.locator(r#"[data-testid^="project-row-"]"#)
        .having_text(name)
}

/// The same, and looks that the row is there.
#[track_caller]
fn add_row_on_host(page: &Page, name: &str) -> Locator {
    let row = add_on_host(page, name);
    expect(&row).to_have_count(1);
    row
}

/// Asks for a new project in the menu of a new group, and gives back the group.
#[track_caller]
fn add_project_to_new_group(page: &Page) -> String {
    let group: String = page.read(
        "async () => {
          const store = window.__zustandStores.project;
          return (await store.getState().createGroup({ name: 'Servers' })).id;
        }",
        (),
    );
    page.get_by_test_id(&format!("project-group-{group}"))
        .right_click();
    page.get_by_test_id("group-context-menu")
        .locator("text=Add project")
        .click();
    group
}

/// The project is in the group. The next case finds no group.
#[track_caller]
fn expect_in_group(page: &Page, name: &str, group: &str) {
    let rows = page.locator(&format!(
        r#"[data-sidebar-group-list="{group}"] [data-testid^="project-row-"]"#
    ));
    expect(&rows.having_text(name)).to_have_count(1);
    page.evaluate_with(
        "(group) => window.__zustandStores.project.getState().deleteGroup(group)",
        group,
    );
}

fn into_a_group() {
    let page = open();
    add_host(&page);
    let group = add_project_to_new_group(&page);
    page.get_by_test_id("add-project-host").click();
    let form = page.get_by_test_id("add-remote-project");
    let name = unique("grouped");
    folder(&form).fill(&format!("/srv/{name}"));
    submit(&form);
    expect(&form).to_have_count(0);
    expect_in_group(&page, &name, &group);
}

fn this_computer_into_a_group() {
    let page = open();
    add_host(&page);
    let name = unique("local");
    set_mock(
        &page,
        "__mockFolderPath",
        &json!(format!("/mock/path/{name}")),
    );
    let group = add_project_to_new_group(&page);
    page.get_by_test_id("add-project-this-computer").click();
    expect_in_group(&page, &name, &group);
}

/// The core is asked by then, so the project comes whatever the user does with the form.
fn cancel_while_it_creates() {
    let page = open();
    add_host(&page);
    let current = "async () => (await window.electronAPI.projects.getCurrent())?.id ?? null";
    let before = page.evaluate(current);
    page.evaluate(
        "() => {
          const { projects } = window.electronAPI;
          window.__create = projects.create;
          projects.create = async (...asked) => {
            await new Promise((resolve) => { window.__answerCreate = resolve; });
            return window.__create(...asked);
          };
        }",
    );
    let group = add_project_to_new_group(&page);
    page.get_by_test_id("add-project-host").click();
    let form = page.get_by_test_id("add-remote-project");
    let name = unique("closed");
    folder(&form).fill(&format!("/srv/{name}"));
    submit(&form);
    poll(|| page.evaluate("() => Boolean(window.__answerCreate)")).to_be(true);

    form.get_by_test_id("add-remote-project-cancel").click();
    expect(&form).to_have_count(0);
    page.evaluate(
        "() => { window.__answerCreate(); window.electronAPI.projects.create = window.__create; }",
    );
    expect_in_group(&page, &name, &group);
    assert_eq!(page.evaluate(current), before);
}

#[track_caller]
fn open_tab(page: &Page, tab: &str) {
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id(&format!("settings-tab-{tab}")).click();
}

#[track_caller]
fn open_ssh_settings(page: &Page) {
    open_tab(page, "ssh");
    expect(&page.get_by_test_id("ssh-hosts-card")).to_be_visible();
}

#[track_caller]
fn close_ssh_settings(page: &Page) {
    escape(page);
    expect(&page.get_by_test_id("ssh-hosts-card")).to_have_count(0);
}

fn host_rows(page: &Page) -> Locator {
    page.get_by_test_id("ssh-host-row")
}

fn project_count(page: &Page) -> Locator {
    page.get_by_test_id("ssh-host-project-count")
}

#[track_caller]
fn remove_host(page: &Page) {
    page.get_by_test_id("ssh-host-remove").click();
    page.get_by_test_id("ssh-remove-host-confirm-confirm")
        .click();
    expect(&host_rows(page)).to_have_count(0);
}

/// Adds a host in the settings, the way a user does.
#[track_caller]
fn add_host_by_hand(page: &Page, name: &str, destination: &str) {
    page.get_by_test_id("ssh-add-host").click();
    page.get_by_test_id("ssh-add-name").fill(name);
    page.get_by_test_id("ssh-add-destination").fill(destination);
    page.get_by_test_id("ssh-add-continue").click();
    page.get_by_test_id("ssh-add-trust-accept").click();
    page.get_by_test_id("ssh-add-submit").click();
}

fn no_host() {
    let page = open();
    let picked = unique("/mock/path/direct");
    set_mock(&page, "__mockFolderPath", &json!(picked));
    click_add_project(&page);
    // The answer of the picker became a project, with no chooser between.
    poll(|| project_paths(&page)).until(|paths| paths.contains(&picked));
    expect(&chooser(&page)).to_have_count(0);
}

fn this_computer() {
    let page = open();
    add_host(&page);
    let picked = unique("/mock/path/chooser");
    set_mock(&page, "__mockFolderPath", &json!(picked));
    click_add_project(&page);
    page.get_by_test_id("add-project-this-computer").click();
    poll(|| project_paths(&page)).until(|paths| paths.contains(&picked));
    expect(&chooser(&page)).to_have_count(0);
}

fn chooser_rows() {
    let page = open();
    add_host(&page);
    let button = page.get_by_test_id("sidebar-new-project-button");
    poll(|| button.count()).until(|count| *count > 0);
    click_add_project(&page);

    let chooser = chooser(&page);
    expect(&chooser).to_be_visible();
    expect(&chooser.get_by_test_id("add-project-this-computer")).to_be_visible();
    let host = chooser.get_by_test_id("add-project-host");
    expect(&host).to_have_count(1);
    expect(&host).to_contain_text("Build server");
    expect(&host).to_contain_text("Connected");
}

fn missing_folder() {
    let page = open();
    add_host(&page);
    set_mock(
        &page,
        "__mockSshFolders",
        &json!({ "/srv/missing": { "exists": false, "isGitRepo": false } }),
    );
    let form = choose_host(&page);
    expect(&form).to_be_visible();
    folder(&form).fill("/srv/missing");
    submit(&form);
    expect(&form.get_by_test_id("add-remote-project-error"))
        .to_contain_text("does not exist on Build server");

    // The name follows the folder until the user types one.
    let name = unique("api");
    let path = format!("/srv/{name}");
    folder(&form).fill(&path);
    expect(&form.get_by_test_id("add-remote-project-name")).to_have_value(&name);
    submit(&form);

    expect(&form).to_have_count(0);
    let created = page.evaluate_with(
        "async (name) => {
          const projects = await window.electronAPI.projects.list();
          return projects.find((project) => project.name === name)?.remote ?? null;
        }",
        &name,
    );
    assert_matches(&created, &json!({ "path": path }));
}

fn host_mark_and_strip() {
    let page = open();
    add_host(&page);
    let row = add_on_host(&page, &unique("chip"));
    let chip = row.get_by_test_id("project-host-chip");
    expect(&chip).to_have_attribute("data-host-state", "connected");
    let strip = page.get_by_test_id("host-degraded-strip");
    expect(&strip).to_have_count(0);

    // The host drops. The agents on it are not touched.
    change_hosts(&page, &json!({ "state": "reconnecting" }));
    expect(&chip).to_have_attribute("data-host-state", "reconnecting");
    expect(&strip).to_contain_text("Reconnecting to Build server");
    let reconnect = strip.get_by_test_id("host-degraded-reconnect");
    expect(&reconnect).to_have_count(0);

    change_hosts(&page, &json!({ "state": "unreachable" }));
    expect(&chip).to_have_attribute("data-host-state", "unreachable");
    expect(&strip).to_contain_text("Build server is unreachable");
    expect(&chip).to_have_accessible_description("Build server: Unreachable");

    // When the host itself refuses, the strip says why in its own line.
    change_hosts(&page, &json!({ "state": "unreachable", "detail": HELD }));
    expect(&strip).to_contain_text(HELD);
    expect(&strip)
        .not()
        .to_contain_text("Build server is unreachable");

    // The line is cut short when the name of the other computer is long, so its tip has all of it.
    strip.get_by_test_id("host-degraded-text").hover();
    let tip = page.get_by_role(&Role::of("tooltip"));
    expect(&tip).to_have_text(HELD);
    page.mouse_move(0.0, 0.0);
    expect(&tip).to_have_count(0);

    // The tip of the mark has the same sentence where the word for the state would be.
    chip.hover();
    expect(&chip).to_have_accessible_description(format!("Build server: {HELD}"));
    expect(&chip)
        .not()
        .to_have_accessible_description(pattern("Unreachable", ""));

    open_ssh_settings(&page);
    expect(&page.get_by_test_id("ssh-host-error")).to_contain_text(HELD);
    close_ssh_settings(&page);

    page.evaluate("() => { delete window.__mockSshHosts; }");
    reconnect.click();
    expect(&chip).to_have_attribute("data-host-state", "connected");
    expect(&strip).to_have_count(0);
}

fn one_reconnect() {
    let page = open();
    add_host(&page);
    add_row_on_host(&page, &unique("reconnect"));
    page.evaluate(
        "() => {
          const { ssh } = window.electronAPI;
          window.__reconnect = ssh.reconnectHost;
          window.__reconnectAsked = 0;
          ssh.reconnectHost = async (...asked) => {
            window.__reconnectAsked += 1;
            await new Promise((resolve) => { window.__answerReconnect = resolve; });
            return window.__reconnect(...asked);
          };
        }",
    );
    change_hosts(&page, &json!({ "state": "unreachable" }));
    let reconnect = page
        .get_by_test_id("host-degraded-strip")
        .get_by_test_id("host-degraded-reconnect");
    expect(&reconnect).to_be_enabled();
    reconnect.click();
    expect(&reconnect).to_be_disabled();
    reconnect.click_with(Click {
        force: true,
        ..Click::default()
    });

    // The host stays away, so the button can be used again once the answer is there.
    page.evaluate("() => { window.__answerReconnect(); }");
    expect(&reconnect).to_be_enabled();
    assert_eq!(page.evaluate("() => window.__reconnectAsked"), 1);
    page.evaluate("() => { window.electronAPI.ssh.reconnectHost = window.__reconnect; }");
}

fn press_while_it_drops() {
    let page = open();
    add_host(&page);
    let pressed = add_row_on_host(&page, &unique("pressed"));
    let current = add_row_on_host(&page, &unique("current"));
    expect(&current).to_have_attribute("data-active", "true");
    let chip = pressed.get_by_test_id("project-host-chip");
    expect(&chip).to_have_attribute("data-host-state", "connected");
    chip.hover();
    page.mouse_down();
    change_hosts(&page, &json!({ "state": "unreachable" }));
    // The icon under the pointer is another one before the button comes up.
    expect(&chip).to_have_attribute("data-host-state", "unreachable");
    page.mouse_up();
    expect(&pressed).to_have_attribute("data-active", "true");
}

fn remove_open_project() {
    let page = open();
    add_host(&page);
    let name = unique("gone");
    let row = add_row_on_host(&page, &name);

    open_tab(&page, "ssh");
    page.get_by_test_id("ssh-host-remove").click();
    let dialog = page
        .locator(r#"h3:has-text("Remove host")"#)
        .locator(r#"xpath=ancestor::*[contains(@class, "z-[60]")][1]"#);
    expect(&dialog).to_contain_text(
        "hides its projects and suspends their agents until it is added again, and nothing is deleted.",
    );
    dialog
        .get_by_role(&Role::exactly("button", "Remove"))
        .click();
    expect(&host_rows(&page)).to_have_count(0);

    // The project of this computer opens in place of the removed one, so the tabs of a project stay.
    expect(&page.get_by_test_id("settings-tab-ssh")).to_be_visible();
    expect(&page.get_by_test_id("settings-tab-theme")).to_be_visible();
    let current =
        page.evaluate("async () => (await window.electronAPI.projects.getCurrent())?.name ?? null");
    assert_ne!(current, name, "the removed project is still open");

    escape(&page);
    expect(&row).to_have_count(0);
}

fn agents_of_the_host() {
    let page = open();
    add_host(&page);
    add_on_host(&page, &unique("agents"));
    open_tab(&page, "agent");

    // The version is that of the host. Its own search for programs finds the path, so there is nothing to type.
    let status = page.get_by_test_id("agent-cli-status-claude");
    expect(&status).to_contain_text("v2.1.80");
    let path = page.get_by_test_id("agent-cli-path-claude");
    expect(&path).to_be_disabled();
    expect(&path).to_have_attribute("placeholder", "claude");

    // A host does not say which models there are. The row stays, as a field to type into.
    let model = page.get_by_test_id("project-default-model");
    expect(&model).to_be_visible();
    model.fill("claude-opus-5-5");
    expect(&model).to_have_value("claude-opus-5-5");

    // A host that nobody could ask is not a host without the program.
    set_mock(&page, "__mockHostAgents", &json!({ "claude": "unknown" }));
    status
        .locator(r#"xpath=ancestor::*[.//button[@aria-label="Re-detect agent"]][1]"#)
        .get_by_role(&Role::named("button", "Re-detect agent"))
        .click();
    expect(&status).to_contain_text("Not checked");
    expect(&status).not().to_contain_text("Not found");
    expect(&page.get_by_test_id("agent-cli-detail-claude")).to_contain_text("Connection timed out");
    escape(&page);
}

fn no_model_when_missing() {
    no_model_when("missing");
}

fn no_model_when_unsupported() {
    no_model_when("unsupported");
}

#[track_caller]
fn no_model_when(state: &str) {
    let page = open();
    add_host(&page);
    set_mock(&page, "__mockHostAgents", &json!({ "claude": state }));
    add_on_host(&page, &unique(&format!("nomodel-{state}")));
    open_tab(&page, "agent");
    // This row shows that the tab is drawn.
    expect(&page.get_by_test_id("project-default-agent")).to_be_visible();
    expect(&page.get_by_test_id("project-default-model")).to_have_count(0);
    escape(&page);
}

fn same_address_again() {
    let page = open();
    add_host(&page);
    let row = add_row_on_host(&page, &unique("back"));

    open_ssh_settings(&page);
    remove_host(&page);
    expect(&page.get_by_test_id("ssh-no-hosts")).to_be_visible();
    close_ssh_settings(&page);
    expect(&row).to_have_count(0);

    // Nothing more is asked than for a new host, and the project is back.
    open_ssh_settings(&page);
    add_host_by_hand(&page, "Build server", "dev@host.example.test");
    expect(&host_rows(&page)).to_have_count(1);
    expect(&project_count(&page)).to_have_text("1 project");
    close_ssh_settings(&page);
    expect(&row).to_have_count(1);
}

fn other_address() {
    let page = open();
    add_host(&page);
    let row = add_row_on_host(&page, &unique("stays"));
    open_ssh_settings(&page);
    remove_host(&page);
    add_host_by_hand(&page, "Elsewhere", "dev@other.example.test");
    expect(&project_count(&page)).to_have_text("0 projects");
    close_ssh_settings(&page);
    expect(&row).to_have_count(0);
}

fn clear_data() {
    let page = open();
    add_host(&page);
    let name = unique("clear");
    let row = add_row_on_host(&page, &name);

    open_ssh_settings(&page);
    expect(&project_count(&page)).to_have_text("1 project");
    let clear = page.get_by_test_id("ssh-host-clear-data");
    clear.click();
    let list = page.get_by_test_id("ssh-clear-data-projects");
    expect(&list).to_contain_text(&name);
    expect(&list).to_contain_text(format!("/srv/{name}"));
    page.get_by_test_id("ssh-clear-data-confirm-confirm")
        .click();

    // The host stays, and nothing is left to clear.
    expect(&host_rows(&page)).to_have_count(1);
    expect(&project_count(&page)).to_have_text("0 projects");
    expect(&clear).to_have_count(0);
    close_ssh_settings(&page);
    expect(&row).to_have_count(0);
}

fn folders_left() {
    let page = open();
    add_host(&page);
    add_row_on_host(&page, &unique("left-a"));
    let first = "/mock/remote-projects/first-left/.kangentic";
    let second = "/mock/remote-projects/second-left/.kangentic";
    set_mock(
        &page,
        "__mockClearHostDataFoldersLeft",
        &json!([{ "path": first, "reported": false }, { "path": second, "reported": true }]),
    );

    open_ssh_settings(&page);
    page.get_by_test_id("ssh-host-clear-data").click();
    page.get_by_test_id("ssh-clear-data-confirm-confirm")
        .click();

    let toasts = page
        .get_by_test_id("toast")
        .having_text("Couldn't delete project folder");
    expect(&toasts).to_have_count(2);
    expect(&toasts.having_text(format!("{first} is still on disk."))).to_have_count(1);
    expect(&toasts.having_text(format!("{second} is still on disk."))).to_have_count(1);

    // They stay until somebody closes them, and would cover the next case. None takes a click while the settings are open.
    close_ssh_settings(&page);
    toasts.first().get_by_test_id("toast-body").click();
    expect(&toasts).to_have_count(1);
    toasts.first().get_by_test_id("toast-body").click();
    // Such a notice never goes by itself, so only the click can have closed it.
    expect(&toasts).that_stays().to_have_count(0);
}

fn clear_data_cancelled() {
    let page = open();
    add_host(&page);
    let clear = page.get_by_test_id("ssh-host-clear-data");
    open_ssh_settings(&page);
    expect(&clear).to_have_count(0);
    close_ssh_settings(&page);

    add_row_on_host(&page, &unique("keep"));
    open_ssh_settings(&page);
    clear.click();
    page.get_by_test_id("ssh-clear-data-confirm-cancel").click();
    expect(&project_count(&page)).to_have_text("1 project");
}

/// The form for a folder on the host.
#[track_caller]
fn open_form(page: &Page) -> Locator {
    add_host(page);
    let form = choose_host(page);
    expect(&form).to_be_visible();
    form
}

/// The suggestions lie on the page, outside of the dialog.
fn suggestions(page: &Page) -> Locator {
    page.get_by_test_id("add-remote-project-suggestion")
}

fn directory_name() {
    let page = open();
    let form = open_form(&page);
    expect(&form.get_by_text_exactly("Directory")).to_be_visible();
    expect(&form.get_by_test_id("field-hint")).to_have_count(0);
    expect(&form.get_by_role(&Role::named("button", "About Directory")))
        .to_have_accessible_description(pattern("inside your home", ""));
}

fn suggestions_by_mouse() {
    let page = open();
    let form = open_form(&page);
    let field = folder(&form);
    let suggestions = suggestions(&page);
    field.fill("~/co");
    expect(&suggestions).to_have_texts(&["code"]);

    suggestions.first().click();
    expect(&field).to_have_value("~/code/");
    // Behind the name of a repository stands the mark `git`.
    expect(&suggestions).to_have_texts(&["apigit", "webgit"]);

    // The name follows a chosen folder as it does a typed one.
    field.fill("~/code/ap");
    expect(&suggestions).to_have_texts(&["apigit"]);
    suggestions.first().click();
    expect(&form.get_by_test_id("add-remote-project-name")).to_have_value("api");
}

fn suggestions_by_keys() {
    let page = open();
    let form = open_form(&page);
    let field = folder(&form);
    field.fill("~/");
    expect(&suggestions(&page)).to_have_count(2);

    field.press("ArrowDown");
    field.press("ArrowDown");
    field.press("Enter");

    expect(&field).to_have_value("~/notes/");
    expect(&form).to_be_visible();
}

fn suggestions_and_escape() {
    let page = open();
    let form = open_form(&page);
    let field = folder(&form);
    field.fill("~/");
    expect(&suggestions(&page)).to_have_count(2);
    expect(&field).to_have_attribute("aria-controls", "add-remote-project-suggestions");
    expect(&page.locator("#add-remote-project-suggestions")).to_be_visible();

    field.press("Escape");
    expect(&suggestions(&page)).to_have_count(0);
    // A dialog that this Escape closed too would still be there while it fades.
    let_any_close_finish(&page);
    expect(&form).to_be_visible();

    field.press("Escape");
    expect(&form).to_have_count(0);
}

fn stale_reason() {
    let page = open();
    let form = open_form(&page);
    set_mock(
        &page,
        "__mockSshFolderError",
        &json!("The link to the host is down."),
    );
    let field = folder(&form);
    field.fill("~/code/");
    let reason = form.get_by_test_id("add-remote-project-suggestions-error");
    expect(&reason).to_contain_text("link to the host is down");
    // What was typed stays.
    expect(&field).to_have_value("~/code/");

    page.evaluate("() => { delete window.__mockSshFolderError; }");
    change_hosts(&page, &json!({ "state": "reconnecting" }));
    expect(&reason).to_have_count(0);
}

fn no_match() {
    let page = open();
    let form = open_form(&page);
    // Notes which folder the host has answered for.
    page.evaluate(
        "() => {
          const { ssh } = window.electronAPI;
          const original = ssh.listDirectories;
          window.__answeredListings = [];
          ssh.listDirectories = async (host, directory) => {
            try {
              return await original(host, directory);
            } finally {
              window.__answeredListings.push(directory);
              ssh.listDirectories = original;
            }
          };
        }",
    );
    let field = folder(&form);
    field.fill("~/nowhere/sub");
    expect(&field).to_have_value("~/nowhere/sub");
    // Before the answer is there, no list would only mean that nobody has asked yet.
    let answered = || -> Vec<String> { page.read("() => window.__answeredListings", ()) };
    poll(answered).until(|folders| folders.join(",").contains("nowhere"));
    settle_frames(&page, 2);
    expect(&page.get_by_test_id("add-remote-project-suggestions")).to_have_count(0);
    expect(&form.get_by_test_id("add-remote-project-suggestions-error")).to_have_count(0);
}

fn browse() {
    let page = open();
    let form = open_form(&page);
    let browse = form.get_by_test_id("add-remote-project-browse");
    expect(&browse).to_be_enabled();
    // The press comes while the suggestions are open. As they close, the button must not move away under the pointer.
    expect(&suggestions(&page)).to_have_count(2);
    browse.click();

    let entries = form.get_by_test_id("add-remote-project-browse-entry");
    expect(&entries).to_have_texts(&["code", "notes"]);
    entries.having_text("code").click();
    let crumbs = form.get_by_test_id("add-remote-project-crumb");
    expect(&crumbs).to_have_texts(&["~", "code"]);
    expect(&entries).to_have_texts(&["apigit", "webgit"]);

    crumbs.first().click();
    expect(&entries).to_have_texts(&["code", "notes"]);

    entries.having_text("code").click();
    entries.having_text("api").click();
    form.get_by_test_id("add-remote-project-browse-choose")
        .click();

    expect(&form.get_by_test_id("add-remote-project-browser")).to_have_count(0);
    expect(&folder(&form)).to_have_value("/home/dev/code/api");
}

fn browse_cancelled() {
    let page = open();
    let form = open_form(&page);
    let field = folder(&form);
    field.fill("~/notes");
    form.get_by_test_id("add-remote-project-browse").click();
    form.get_by_test_id("add-remote-project-browse-entry")
        .first()
        .click();
    form.get_by_test_id("add-remote-project-browse-cancel")
        .click();
    expect(&field).to_have_value("~/notes");
}

fn cancel_while_it_checks() {
    let page = open();
    add_host(&page);
    page.evaluate(
        "() => {
          const { ssh } = window.electronAPI;
          window.__probe = ssh.probeRemoteFolder;
          ssh.probeRemoteFolder = async (...asked) => {
            await new Promise((resolve) => { window.__answerProbe = resolve; });
            return window.__probe(...asked);
          };
        }",
    );
    let form = choose_host(&page);
    let path = unique("/srv/cancelled");
    folder(&form).fill(&path);
    submit(&form);
    poll(|| page.evaluate("() => Boolean(window.__answerProbe)")).to_be(true);

    form.get_by_test_id("add-remote-project-cancel").click();
    expect(&form).to_have_count(0);
    // The answer comes, and the page draws twice with it.
    page.evaluate(
        "async () => {
          window.__answerProbe();
          for (let frame = 0; frame < 2; frame += 1) await new Promise((resolve) => requestAnimationFrame(resolve));
        }",
    );

    let on_hosts: Vec<Option<String>> = page.read(
        "async () => (await window.electronAPI.projects.list()).map((project) => project.remote?.path ?? null)",
        (),
    );
    assert!(
        !on_hosts.contains(&Some(path)),
        "the cancelled project is there: {on_hosts:?}"
    );
    page.evaluate("() => { window.electronAPI.ssh.probeRemoteFolder = window.__probe; }");
}

fn host_away() {
    let page = open();
    add_host(&page);
    set_mock(
        &page,
        "__mockSshFolderError",
        &json!("Build server is not connected."),
    );
    let form = choose_host(&page);
    folder(&form).fill("/srv/api");
    submit(&form);
    let error = form.get_by_test_id("add-remote-project-error");
    expect(&error).to_contain_text("Build server is not connected.");
    expect(&error).not().to_contain_text("does not exist");
}

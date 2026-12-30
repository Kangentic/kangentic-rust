//! Settings > SSH: the hosts that projects can live on, and the steps that add, change and remove one.
//!
//! A host is only added after the user saw its key and trusted it. A password never stays in the form after an attempt that failed,
//! and an answer that comes after the form was closed lands nowhere. The core is a stand-in, so the hosts and their keys are made up.
use serde_json::{Value, json};

use crate::app::{create_project, launch_page, launch_with, run_id, settle_frames};
use crate::board::let_any_close_finish;
use crate::expect::expect;
use crate::locator::{Find, Locator, Role};
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "shows an empty list and the ssh client it found",
        empty_list,
    ),
    (
        "asks for the ssh client again when the tab opens, past the answer main has kept",
        client_asked_again,
    ),
    (
        "says the list could not be read, and not that there are no hosts, when listing fails",
        unreadable_list,
    ),
    (
        "adds a host through the fingerprint step and shows it connected",
        host_added,
    ),
    (
        "choosing a key file > fills the path from the picker, and keeps Add host disabled until there is one",
        key_file_chosen,
    ),
    (
        "choosing a key file > lands nowhere when Add host is cancelled while the file dialog is open, and a reopened form has no stale path",
        key_file_after_cancel,
    ),
    (
        "stays closed when Cancel is pressed while the host key is still being read",
        cancel_while_the_key_is_read,
    ),
    (
        "locks the address field of Add host while its key is being read, so the answer cannot land on another address",
        locked_address_of_a_new_host,
    ),
    (
        "locks the address field of a host edit while the new address's key is being read",
        locked_address_of_an_edit,
    ),
    (
        "clears the password after a refused add, and keeps the rest of the form",
        password_after_a_refusal,
    ),
    (
        "shows an unreachable host with ssh's words, and reconnecting clears it",
        unreachable_host,
    ),
    (
        "a host whose key changed > shows the key before and now, and trusts nothing until the user confirms",
        new_key_shown,
    ),
    (
        "a host whose key changed > trusts the fingerprint it showed, and closes",
        new_key_trusted,
    ),
    (
        "asks before removing a host, and removing takes the row away",
        host_removed,
    ),
    (
        "shows the program version and its terminal count on a connected host, and says when it is older than the app",
        program_of_a_host,
    ),
    (
        "address suggestions from the SSH config > suggests names from the config as you type, with the machine each one is, and a pick fills the address",
        suggestion_picked,
    ),
    (
        "address suggestions from the SSH config > moves through the suggestions with the arrow keys, and Enter picks one instead of continuing",
        suggestion_by_keys,
    ),
    (
        "address suggestions from the SSH config > offers nothing for an address that is not a config name, and Continue is not covered by a list",
        no_suggestion,
    ),
    (
        "address suggestions from the SSH config > Escape closes the suggestions and leaves the panel and the form open",
        suggestions_closed_by_escape,
    ),
    (
        "editing a host in place > saves a new name at once, with no key to trust",
        new_name,
    ),
    (
        "editing a host in place > shows the new address's key first, and saves the address only once it is trusted",
        new_address,
    ),
    (
        "editing a host in place > takes a new address with Enter twice: the first shows its key, the second saves it",
        new_address_by_enter,
    ),
    (
        "editing a host in place > needs a new sign-in with a new address when the key Kangentic made was for the old one",
        new_address_needs_a_sign_in,
    ),
    (
        "editing a host in place > keeps the form open with the reason in place when saving is refused, and drops the password",
        refused_edit,
    ),
]);

const OLD_FINGERPRINT: &str = "SHA256:b7Hc1nUe5oYw2DpQzR8kLm0XjVt3sAiG9fKq4NxE6yM";
const NEW_FINGERPRINT: &str = "SHA256:Zk3Qn8vL0t1mXq5bPcR7yHdE2uWf9aJsKoT4iVgN6xA";

/// The app with a project. The settings are still closed, so a case can set up what they will find.
#[track_caller]
fn launch() -> Page {
    let page = launch_page();
    create_project(&page, &format!("SSH Test {}", run_id()));
    page
}

#[track_caller]
fn open_ssh_tab(page: &Page) {
    page.get_by_test_id("settings-button").click();
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_visible(3_000);
    page.get_by_test_id("settings-tab-ssh").click();
    expect(&page.get_by_test_id("ssh-hosts-card")).to_be_visible();
}

#[track_caller]
fn close_settings(page: &Page) {
    page.evaluate(
        "() => {
          document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
        }",
    );
    page.locator(r#"h2:has-text("Settings")"#)
        .wait_hidden(2_000);
}

#[track_caller]
fn set_mock(page: &Page, name: &str, value: Value) {
    page.evaluate_with(
        "([name, value]) => { window[name] = value; }",
        json!([name, value]),
    );
}

#[track_caller]
fn add_host(page: &Page, name: &str, destination: &str, sign_in: Value) {
    page.evaluate_with(
        "async (host) => { await window.electronAPI.ssh.addHost(host); }",
        json!({
            "name": name,
            "destination": destination,
            "signIn": sign_in,
            "expectedFingerprint": "SHA256:x",
        }),
    );
}

fn config_sign_in() -> Value {
    json!({ "method": "config" })
}

/// Has the list answer with one host out of reach.
#[track_caller]
fn seed_unreachable_host(page: &Page, detail: &str, projects: u32) {
    let since = "2026-11-03T00:00:00.000Z";
    let host = json!({
        "id": "h1", "name": "Lab", "destination": "lab",
        "key_path": null, "key_created": false, "created_at": since,
    });
    let status = json!({
        "host": host, "state": "unreachable", "detail": detail, "since": since, "projectCount": projects,
    });
    set_mock(page, "__mockSshHosts", json!([status]));
}

#[track_caller]
fn seed_changed_key(page: &Page) {
    let detail = "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@";
    seed_unreachable_host(page, detail, 0);
}

/// The key of a host stays on its way until `release_probe`.
#[track_caller]
fn hold_probe(page: &Page) {
    page.evaluate(
        "() => {
          window.__mockSshProbeGate = new Promise((resolve) => { window.__releaseSshProbe = resolve; });
        }",
    );
}

/// As `hold_probe`. The answer is a refusal then, so the form stays at the address.
#[track_caller]
fn hold_probe_that_will_be_refused(page: &Page) {
    hold_probe(page);
    let reason = "ssh: connect to host lab port 22: Connection refused";
    set_mock(page, "__mockSshProbeError", json!(reason));
}

#[track_caller]
fn release_probe(page: &Page) {
    page.evaluate("() => { window.__releaseSshProbe(); }");
}

/// Opens Add host and fills its first step. The tab is open.
#[track_caller]
fn fill_details(page: &Page, name: &str, destination: &str) {
    page.get_by_test_id("ssh-add-host").click();
    page.get_by_test_id("ssh-add-name").fill(name);
    page.get_by_test_id("ssh-add-destination").fill(destination);
}

#[track_caller]
fn go_to_sign_in(page: &Page, name: &str, destination: &str) {
    fill_details(page, name, destination);
    page.get_by_test_id("ssh-add-continue").click();
    page.get_by_test_id("ssh-add-trust-accept").click();
}

#[track_caller]
fn go_to_key_file(page: &Page) {
    go_to_sign_in(page, "Lab", "dev@lab.example.test");
    page.get_by_test_id("ssh-signin-key-file").click();
}

fn empty_list() {
    let page = launch();
    open_ssh_tab(&page);
    expect(&page.get_by_test_id("ssh-no-hosts")).to_be_visible();
    expect(&page.get_by_test_id("ssh-add-host")).to_be_visible();
    expect(&page.get_by_test_id("ssh-client-status-label")).to_have_text("ssh found");
    expect(&page.get_by_test_id("ssh-client-status-text")).to_contain_text("OpenSSH");
}

fn client_asked_again() {
    let page = launch();
    // The first answer is kept for whoever asks. So ssh that is gone since then shows only when the tab asks again.
    page.evaluate("async () => { await window.electronAPI.ssh.detectClient(); }");
    set_mock(
        &page,
        "__mockSshClient",
        json!({ "found": false, "version": null, "error": "spawn ssh ENOENT" }),
    );
    open_ssh_tab(&page);
    expect(&page.get_by_test_id("ssh-client-status-label")).to_have_text("ssh not found");
    expect(&page.get_by_test_id("ssh-client-status-text")).to_contain_text("spawn ssh ENOENT");
}

fn unreadable_list() {
    // It has to be the very first answer. After an earlier one the app would know that there are no hosts.
    let page = launch_with(
        "__mockSshListError",
        &json!("The list of hosts could not be read."),
    );
    page.get_by_test_id("settings-button").click();
    page.get_by_test_id("settings-tab-ssh").click();
    expect(&page.get_by_test_id("ssh-hosts-card")).to_be_visible();
    expect(&page.get_by_test_id("ssh-hosts-load-error")).to_contain_text("could not be read");
    expect(&page.get_by_test_id("ssh-no-hosts")).to_have_count(0);
}

fn host_added() {
    let page = launch();
    open_ssh_tab(&page);
    fill_details(&page, "Build server", "dev@build.example.test");
    page.get_by_test_id("ssh-add-continue").click();

    // The key shows before anything is trusted or added.
    let row = page.get_by_test_id("ssh-host-row");
    expect(&page.get_by_test_id("ssh-add-fingerprint")).to_contain_text("SHA256:");
    expect(&row).to_have_count(0);

    page.get_by_test_id("ssh-add-trust-accept").click();
    expect(&page.get_by_test_id("ssh-add-signin")).to_be_visible();
    page.get_by_test_id("ssh-add-submit").click();

    expect(&row).to_have_count(1);
    expect(&row.get_by_test_id("ssh-host-name")).to_have_text("Build server");
    expect(&row.get_by_test_id("ssh-host-destination")).to_have_text("dev@build.example.test");
    expect(&row.get_by_test_id("ssh-host-connection")).to_have_text("Connected");
    expect(&row.get_by_test_id("ssh-host-project-count")).to_have_text("0 projects");
    expect(&page.get_by_test_id("ssh-add-panel")).to_have_count(0);
}

fn key_file_chosen() {
    let page = launch();
    open_ssh_tab(&page);
    go_to_key_file(&page);
    let submit = page.get_by_test_id("ssh-add-submit");
    expect(&submit).to_be_disabled();

    let key_file = r"C:\Users\dev\.ssh\id_ed25519";
    set_mock(&page, "__mockFilePath", json!(key_file));
    page.get_by_test_id("ssh-add-key-choose").click();
    expect(&page.get_by_test_id("ssh-add-key-path")).to_have_value(key_file);
    expect(&submit).to_be_enabled();
}

fn key_file_after_cancel() {
    let page = launch();
    open_ssh_tab(&page);
    go_to_key_file(&page);
    set_mock(
        &page,
        "__mockFilePath",
        json!(r"C:\Users\dev\.ssh\id_stale"),
    );
    page.evaluate(
        "() => {
          window.__mockFileGate = new Promise((resolve) => { window.__releaseFileDialog = resolve; });
        }",
    );
    page.get_by_test_id("ssh-add-key-choose").click();
    page.get_by_test_id("ssh-add-cancel").click();
    expect(&page.get_by_test_id("ssh-add-panel")).to_have_count(0);

    // The file is chosen only now. Whatever that still changes is there some frames later.
    page.evaluate(
        "() => {
          window.__releaseFileDialog();
          window.__mockFileGate = undefined;
        }",
    );
    settle_frames(&page, 5);

    go_to_key_file(&page);
    expect(&page.get_by_test_id("ssh-add-key-path")).to_have_value("");
    expect(&page.get_by_test_id("ssh-add-submit")).to_be_disabled();
}

fn cancel_while_the_key_is_read() {
    let page = launch();
    hold_probe(&page);
    open_ssh_tab(&page);
    fill_details(&page, "Slow", "slow");
    page.get_by_test_id("ssh-add-continue").click();
    page.get_by_test_id("ssh-add-cancel").click();
    let panel = page.get_by_test_id("ssh-add-panel");
    expect(&panel).to_have_count(0);

    release_probe(&page);
    // A late answer would have drawn the form again by then.
    settle_frames(&page, 2);
    expect(&panel).to_have_count(0);
    expect(&page.get_by_test_id("ssh-add-trust")).to_have_count(0);
    expect(&page.get_by_test_id("ssh-add-host")).to_be_visible();
}

fn locked_address_of_a_new_host() {
    let page = launch();
    hold_probe_that_will_be_refused(&page);
    open_ssh_tab(&page);
    fill_details(&page, "Slow", "slow");
    let destination = page.get_by_test_id("ssh-add-destination");
    expect(&destination).to_be_editable();

    page.get_by_test_id("ssh-add-continue").click();
    expect(&destination).not().to_be_editable();
    release_probe(&page);
    expect(&destination).to_be_editable();
}

fn locked_address_of_an_edit() {
    let page = launch();
    let destination = open_edit_form(&page, config_sign_in());
    destination.fill("dev@lab2.example.test");
    expect(&destination).to_be_editable();

    hold_probe_that_will_be_refused(&page);
    page.get_by_test_id("ssh-edit-save").click();
    expect(&destination).not().to_be_editable();
    release_probe(&page);
    expect(&destination).to_be_editable();
}

fn password_after_a_refusal() {
    let page = launch();
    set_mock(
        &page,
        "__mockSshAddError",
        json!("Permission denied (password)."),
    );
    open_ssh_tab(&page);
    go_to_sign_in(&page, "Lab", "lab");
    page.get_by_test_id("ssh-signin-password").click();
    let password = page.get_by_test_id("ssh-add-password");
    password.fill("wrong");
    page.get_by_test_id("ssh-add-submit").click();

    let error = page.get_by_test_id("ssh-add-error");
    expect(&error).to_contain_text("Permission denied (password).");
    expect(&password).to_have_value("");
    expect(&page.get_by_test_id("ssh-host-row")).to_have_count(0);
}

fn unreachable_host() {
    let page = launch();
    let detail = "ssh: connect to host lab port 22: Connection timed out";
    seed_unreachable_host(&page, detail, 2);
    open_ssh_tab(&page);
    let row = page.get_by_test_id("ssh-host-row");
    expect(&row.get_by_test_id("ssh-host-connection")).to_have_text("Unreachable");
    expect(&row.get_by_test_id("ssh-host-error")).to_contain_text("Connection timed out");
    expect(&row.get_by_test_id("ssh-host-project-count")).to_have_text("2 projects");
    expect(&row.get_by_test_id("ssh-host-reconnect")).to_be_visible();
    expect(&row.get_by_test_id("ssh-host-trust-new-key")).to_have_count(0);
}

/// The host and the key that the user trusted. `null` is none.
#[track_caller]
fn trusted_key(page: &Page) -> Value {
    page.evaluate("() => window.__mockSshTrustedNewKey ?? null")
}

fn new_key_shown() {
    let page = launch();
    seed_changed_key(&page);
    open_ssh_tab(&page);
    let trust = page.get_by_test_id("ssh-host-trust-new-key");
    expect(&trust).to_be_visible();
    // The button is beside the other ones of the row, and not below the error.
    let below_the_error = page.get_by_test_id("ssh-host-error").locator("button");
    expect(&below_the_error).to_have_count(0);

    trust.click();
    let dialog = page.get_by_test_id("ssh-trust-new-key");
    expect(&dialog).to_contain_text("New host key");
    let before = dialog.get_by_test_id("ssh-trust-previous-fingerprint");
    expect(&before).to_have_text(OLD_FINGERPRINT);
    let now = dialog.get_by_test_id("ssh-trust-new-fingerprint");
    expect(&now).to_have_text(NEW_FINGERPRINT);

    dialog.get_by_test_id("ssh-trust-new-key-cancel").click();
    expect(&dialog).to_have_count(0);
    assert_eq!(trusted_key(&page), Value::Null);
}

fn new_key_trusted() {
    let page = launch();
    seed_changed_key(&page);
    open_ssh_tab(&page);
    page.get_by_test_id("ssh-host-trust-new-key").click();
    page.get_by_test_id("ssh-trust-new-key-confirm").click();
    expect(&page.get_by_test_id("ssh-trust-new-key")).to_have_count(0);
    assert_eq!(
        trusted_key(&page),
        json!({ "hostId": "h1", "fingerprint": NEW_FINGERPRINT })
    );
}

fn host_removed() {
    let page = launch();
    add_host(&page, "Lab", "lab", config_sign_in());
    open_ssh_tab(&page);
    let row = page.get_by_test_id("ssh-host-row");
    expect(&row).to_have_count(1);

    let question = page
        .locator(r#"h3:has-text("Remove host")"#)
        .locator(r#"xpath=ancestor::*[contains(@class, "z-[60]")][1]"#);
    let remove = row.get_by_test_id("ssh-host-remove");
    remove.click();
    // The host has no project, so there is nothing more to say.
    expect(&question)
        .to_contain_text("Removing \"Lab\" forgets the connection, and nothing is deleted.");
    question
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    expect(&question).to_have_count(0);
    expect(&row).to_have_count(1);

    remove.click();
    question
        .get_by_role(&Role::exactly("button", "Remove"))
        .click();
    expect(&row).to_have_count(0);
}

fn program_of_a_host() {
    let page = launch();
    add_host(&page, "Build", "build", config_sign_in());
    open_ssh_tab(&page);
    let row = page.get_by_test_id("ssh-host-row");
    let version = row.get_by_test_id("ssh-host-program-version");
    let terminals = row.get_by_test_id("ssh-host-program-sessions");
    expect(&row).to_have_count(1);
    expect(&version).to_have_text("Program 0.53.0");
    expect(&terminals).to_have_text("2 terminals running");
    close_settings(&page);

    // A program that was running before the app's update keeps its own version.
    set_mock(
        &page,
        "__mockSshHostProgram",
        json!({
            "version": "0.52.0",
            "appVersion": "0.53.0",
            "startedAt": "2026-12-16T09:00:00.000Z",
            "liveSessions": 1,
            "installedVersions": ["0.52.0", "0.53.0"],
        }),
    );
    open_ssh_tab(&page);
    expect(&version).to_have_text("Program 0.52.0 (this app is 0.53.0)");
    expect(&terminals).to_have_text("1 terminal running");
}

/// Opens Add host, and gives its address field.
#[track_caller]
fn open_add_form(page: &Page) -> Locator {
    open_ssh_tab(page);
    page.get_by_test_id("ssh-add-host").click();
    let destination = page.get_by_test_id("ssh-add-destination");
    expect(&destination).to_be_visible();
    destination
}

fn suggestions(page: &Page) -> Locator {
    page.get_by_test_id("ssh-add-destination-suggestion")
}

fn suggestion_picked() {
    let page = launch();
    let destination = open_add_form(&page);
    let suggestions = suggestions(&page);
    expect(&suggestions).to_have_count(0);
    destination.fill("b");
    expect(&suggestions).to_have_texts(&["build-boxdev@build.example.test"]);

    suggestions.first().click();
    expect(&destination).to_have_value("build-box");
    // A whole name is not offered again.
    expect(&suggestions).to_have_count(0);
}

fn suggestion_by_keys() {
    let page = launch();
    let destination = open_add_form(&page);
    page.get_by_test_id("ssh-add-name").fill("Lab");
    destination.fill("g");
    expect(&suggestions(&page)).to_have_count(2);
    for key in ["ArrowDown", "ArrowDown", "ArrowUp", "Enter"] {
        destination.press(key);
    }
    expect(&destination).to_have_value("gpu-rig");
    expect(&page.get_by_test_id("ssh-add-trust")).to_have_count(0);
}

fn no_suggestion() {
    let page = launch();
    let destination = open_add_form(&page);
    page.get_by_test_id("ssh-add-name").fill("Lab");
    destination.fill("dev@lab.example.test");
    expect(&suggestions(&page)).to_have_count(0);
    page.get_by_test_id("ssh-add-continue").click();
    expect(&page.get_by_test_id("ssh-add-fingerprint")).to_be_visible();
}

fn suggestions_closed_by_escape() {
    let page = launch();
    let destination = open_add_form(&page);
    let suggestions = suggestions(&page);
    destination.fill("b");
    expect(&suggestions).to_have_count(1);

    destination.press("Escape");
    expect(&suggestions).to_have_count(0);
    let_any_close_finish(&page);
    expect(&page.get_by_test_id("ssh-add-panel")).to_be_visible();
    expect(&page.locator(r#"h2:has-text("Settings")"#)).to_be_visible();

    destination.fill("bu");
    expect(&suggestions).to_have_count(1);
}

/// Adds the host Lab, opens its form, and gives the address field.
#[track_caller]
fn open_edit_form(page: &Page, sign_in: Value) -> Locator {
    add_host(page, "Lab", "dev@lab.example.test", sign_in);
    open_ssh_tab(page);
    page.get_by_test_id("ssh-host-edit").click();
    expect(&page.get_by_test_id("ssh-edit-form")).to_be_visible();
    page.get_by_test_id("ssh-edit-destination")
}

fn new_name() {
    let page = launch();
    open_edit_form(&page, config_sign_in());
    page.get_by_test_id("ssh-edit-name").fill("Build server");
    let save = page.get_by_test_id("ssh-edit-save");
    expect(&save).to_have_text("Save");
    save.click();
    expect(&page.get_by_test_id("ssh-edit-form")).to_have_count(0);
    expect(&page.get_by_test_id("ssh-host-name")).to_have_text("Build server");
    expect(&page.get_by_test_id("ssh-host-destination")).to_have_text("dev@lab.example.test");
}

fn new_address() {
    let page = launch();
    let destination = open_edit_form(&page, config_sign_in());
    destination.fill("dev@lab2.example.test");
    let save = page.get_by_test_id("ssh-edit-save");
    expect(&save).to_have_text("Continue");
    save.click();

    expect(&page.get_by_test_id("ssh-edit-fingerprint")).to_contain_text("SHA256:");
    expect(&save).to_have_text("Trust this key and save");
    // Nothing is saved while the key only shows.
    let saved =
        page.evaluate("async () => (await window.electronAPI.ssh.listHosts())[0].host.destination");
    assert_eq!(saved, "dev@lab.example.test");

    save.click();
    expect(&page.get_by_test_id("ssh-edit-form")).to_have_count(0);
    expect(&page.get_by_test_id("ssh-host-destination")).to_have_text("dev@lab2.example.test");
}

fn new_address_by_enter() {
    let page = launch();
    let destination = open_edit_form(&page, config_sign_in());
    destination.fill("dev@lab2.example.test");
    // A real host takes a while, so the field is locked for more than a frame.
    hold_probe(&page);
    destination.press("Enter");
    expect(&destination).not().to_be_editable();
    settle_frames(&page, 2);
    expect(&destination).to_be_focused();
    release_probe(&page);
    expect(&page.get_by_test_id("ssh-edit-fingerprint")).to_contain_text("SHA256:");
    expect(&destination).to_be_focused();

    page.press("Enter");
    expect(&page.get_by_test_id("ssh-edit-form")).to_have_count(0);
    expect(&page.get_by_test_id("ssh-host-destination")).to_have_text("dev@lab2.example.test");
}

fn new_address_needs_a_sign_in() {
    let page = launch();
    let made_key = json!({ "method": "create-key", "password": "pw" });
    let destination = open_edit_form(&page, made_key);
    destination.fill("dev@lab2.example.test");
    let note = page.get_by_test_id("ssh-edit-needs-signin");
    let save = page.get_by_test_id("ssh-edit-save");
    expect(&note).to_be_visible();
    expect(&save).to_be_disabled();

    page.get_by_test_id("ssh-edit-signin-password").click();
    expect(&save).to_be_disabled();
    page.get_by_test_id("ssh-edit-password").fill("pw");
    expect(&note).to_have_count(0);
    expect(&save).to_be_enabled();
}

fn refused_edit() {
    let page = launch();
    open_edit_form(&page, config_sign_in());
    page.get_by_test_id("ssh-edit-signin-password").click();
    let password = page.get_by_test_id("ssh-edit-password");
    password.fill("wrong");
    let reason = "Stop the terminals running on this host first.";
    set_mock(&page, "__mockSshUpdateError", json!(reason));
    page.get_by_test_id("ssh-edit-save").click();
    expect(&page.get_by_test_id("ssh-edit-error")).to_contain_text("Stop the terminals");
    expect(&page.get_by_test_id("ssh-edit-form")).to_be_visible();
    expect(&password).to_have_value("");

    page.get_by_test_id("ssh-edit-cancel").click();
    expect(&page.get_by_test_id("ssh-edit-form")).to_have_count(0);
    expect(&page.get_by_test_id("ssh-host-name")).to_have_text("Lab");
}

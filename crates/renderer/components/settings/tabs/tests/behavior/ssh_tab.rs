//! The SSH tab: the cases of `ssh-settings.spec.ts`. Where things stand, what has the keyboard and what Escape closes is
//! seen in the walks.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::{open_project, with};

const OLD_KEY: &str = "SHA256:b7Hc1nUe5oYw2DpQzR8kLm0XjVt3sAiG9fKq4NxE6yM";
const NEW_KEY: &str = "SHA256:Zk3Qn8vL0t1mXq5bPcR7yHdE2uWf9aJsKoT4iVgN6xA";
const KEY_FILE: &str = "C:\\Users\\dev\\.ssh\\id_ed25519";
const ADDRESS: &str = "dev@lab.example.test";
const ADD_ADDRESS: &str = "ssh-add-destination";
const EDIT_ADDRESS: &str = "ssh-edit-destination";
const SAVE: &str = "ssh-edit-save";

fn host(more: Value) -> Value {
    let base = json!({
        "host": {
            "id": "h1", "name": "Lab", "destination": ADDRESS, "key_path": null, "key_created": false,
            "created_at": "2026-11-03T00:00:00.000Z", "removed_at": null, "reveal_pending": false,
        },
        "state": "connected", "detail": null, "since": "2026-11-03T00:00:00.000Z", "projectCount": 0,
    });
    with(base, more)
}

fn unreachable(detail: &str, project_count: u32) -> Value {
    host(json!({ "state": "unreachable", "detail": detail, "projectCount": project_count }))
}

fn changed_key() -> Value {
    unreachable(
        "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@",
        0,
    )
}

fn probe(fingerprint: &str) -> Value {
    json!({ "hostname": "lab", "port": 22, "keyType": "ssh-ed25519", "fingerprint": fingerprint })
}

fn program(version: Option<&str>, live_sessions: u32) -> Value {
    json!({ "ssh.hostProgram": { "ok": {
        "version": version, "appVersion": "0.53.0", "startedAt": "2026-11-03T00:00:00.000Z",
        "liveSessions": live_sessions, "installedVersions": ["0.53.0"],
    } } })
}

/// What main says, with `more` over it.
fn answers(hosts: &[Value], more: Value) -> Value {
    let base = json!({
        "ssh.listHosts": { "ok": hosts },
        "ssh.detectClient": { "ok": { "found": true, "version": "OpenSSH_9.5p1", "error": null } },
        "ssh.listConfigHosts": { "ok": [
            { "alias": "build-box", "hostName": "build.example.test", "user": "dev" },
            { "alias": "gpu-rig", "hostName": "gpu.example.test", "user": "dev" },
            { "alias": "gpu-spare", "hostName": null, "user": null },
        ] },
        "ssh.probeHostKey": { "ok": probe(NEW_KEY) }, "ssh.addHost": { "ok": host(json!({})) },
        "ssh.updateHost": { "ok": host(json!({})) }, "ssh.removeHost": { "ok": null },
        "ssh.clearHostData": { "ok": { "foldersLeft": [] } }, "ssh.reconnectHost": { "ok": host(json!({})) },
        "ssh.checkKeyFile": { "ok": null }, "ssh.trustNewKey": { "ok": host(json!({})) },
        "ssh.probeChangedKey": { "ok": with(probe(NEW_KEY), json!({ "previousFingerprint": OLD_KEY })) },
        "dialog.selectFile": { "ok": KEY_FILE }, "shell.showItemInFolder": { "ok": null },
        "projects.list": { "ok": open_project()["projects"] },
    });
    let base = with(base, program(Some("0.53.0"), 2));
    with(base, more)
}

fn ssh(hosts: &[Value], more: Value) -> TabPage {
    let page = TabPage::open("ssh", open_project(), answers(hosts, more));
    page.asked();
    page
}

/// Main says this from now on.
fn answer(page: &TabPage, hosts: &[Value], more: Value) {
    let answers = serde_json::from_value(answers(hosts, more)).expect("answers");
    page.tabs().main.answers.replace(answers);
}

/// Main keeps this question until `release`.
fn hold(page: &TabPage, name: &str) {
    page.tabs().main.answers.borrow_mut().remove(name);
}

fn release(page: &mut TabPage, name: &'static str, told: Value) {
    page.inside(|tabs| tabs.main.release(name, told));
}

/// What was asked, without the reads that come with every change.
fn did(page: &TabPage) -> Vec<Value> {
    let reads = ["ssh.listHosts", "ssh.hostProgram", "projects.list"];
    let asked = page.asked().into_iter();
    asked
        .filter(|ask| !reads.iter().any(|read| ask[0] == *read))
        .collect()
}

fn text(page: &TabPage, name: &str) -> String {
    page.get(name).text
}

fn value(page: &TabPage, name: &str) -> String {
    page.get(name)
        .attribute("value")
        .unwrap_or_default()
        .to_owned()
}

fn is_there(page: &TabPage, name: &str) -> bool {
    page.find(name).is_some()
}

fn is_read_only(page: &TabPage, name: &str) -> bool {
    let field = page.get(name);
    // Present and empty is on, as in the page.
    field.attribute("readOnly").is_some()
}

/// Opens the form that adds a host, with a name and an address in it.
fn fill_details(page: &mut TabPage, name: &str, address: &str) {
    page.click("ssh-add-host");
    page.type_in("ssh-add-name", name);
    page.type_in(ADD_ADDRESS, address);
}

/// Goes on to the choice of the sign-in.
fn to_sign_in(page: &mut TabPage) {
    fill_details(page, "Lab", ADDRESS);
    page.click("ssh-add-continue");
    page.click("ssh-add-trust-accept");
}

/// The form that edits the only host.
fn editing(more: Value) -> TabPage {
    let mut page = ssh(&[host(json!({}))], more);
    page.click("ssh-host-edit");
    page
}

fn update(input: Value) -> Value {
    json!(["ssh.updateHost", ["h1", input]])
}

#[test]
fn an_empty_list_and_the_client_that_was_found() {
    let page = TabPage::open("ssh", json!({}), answers(&[], json!({})));
    assert_eq!(text(&page, "ssh-no-hosts"), "No hosts yet.");
    assert!(is_there(&page, "ssh-add-host"));
    assert_eq!(text(&page, "ssh-client-status-label"), "ssh found");
    assert_eq!(text(&page, "ssh-client-status-text"), "OpenSSH_9.5p1");
    // Main is told to look again and not to say what it found before.
    assert!(
        page.asked()
            .contains(&json!(["ssh.detectClient", [{ "refresh": true }]]))
    );
}

#[test]
fn a_client_that_is_gone_is_named_with_the_reason() {
    let gone = json!({ "found": false, "version": null, "error": "spawn ssh ENOENT" });
    let page = ssh(&[], json!({ "ssh.detectClient": { "ok": gone } }));
    assert_eq!(text(&page, "ssh-client-status-label"), "ssh not found");
    assert_eq!(text(&page, "ssh-client-status-text"), "spawn ssh ENOENT");
}

#[test]
fn a_list_that_could_not_be_read_is_not_an_empty_one() {
    let failed = json!({ "ssh.listHosts": { "error": "The list of hosts could not be read." } });
    let page = ssh(&[], failed);
    assert_eq!(
        text(&page, "ssh-hosts-load-error"),
        "The list of hosts could not be read."
    );
    assert!(!is_there(&page, "ssh-no-hosts"));
}

#[test]
fn a_host_is_added_through_the_step_with_its_fingerprint() {
    let mut page = ssh(&[], json!({}));
    fill_details(&mut page, " Lab ", " dev@lab.example.test ");
    page.click("ssh-add-continue");
    assert_eq!(did(&page), [json!(["ssh.probeHostKey", [ADDRESS]])]);
    assert_eq!(text(&page, "ssh-add-fingerprint"), NEW_KEY);
    assert!(!is_there(&page, "ssh-host-row"));
    page.click("ssh-add-trust-accept");
    assert!(is_there(&page, "ssh-add-signin"));
    assert!(page.is_checked("ssh-signin-config"));

    answer(&page, &[host(json!({}))], json!({}));
    page.click("ssh-add-submit");
    let input = json!({
        "name": "Lab", "destination": ADDRESS, "signIn": { "method": "config" }, "expectedFingerprint": NEW_KEY,
    });
    assert_eq!(did(&page), [json!(["ssh.addHost", [input]])]);
    assert_eq!(text(&page, "ssh-host-name"), "Lab");
    assert_eq!(text(&page, "ssh-host-destination"), ADDRESS);
    assert_eq!(text(&page, "ssh-host-connection"), "Connected");
    assert_eq!(text(&page, "ssh-host-project-count"), "0 projects");
    assert!(!is_there(&page, "ssh-add-panel"));
}

#[test]
fn a_key_file_comes_from_the_picker() {
    let mut page = ssh(&[], json!({}));
    to_sign_in(&mut page);
    page.click("ssh-signin-key-file");
    assert!(page.get("ssh-add-submit").is_disabled());
    did(&page);
    page.click("ssh-add-key-choose");
    let options = json!({ "title": "Private key", "defaultPath": "~/.ssh" });
    assert_eq!(
        did(&page),
        [
            json!(["dialog.selectFile", [options]]),
            json!(["ssh.checkKeyFile", [KEY_FILE]])
        ]
    );
    assert_eq!(value(&page, "ssh-add-key-path"), KEY_FILE);
    page.click("ssh-add-submit");
    let sign_in = json!({ "method": "key-file", "keyFilePath": KEY_FILE });
    assert_eq!(did(&page)[0][1][0]["signIn"], sign_in);
}

#[test]
fn a_picker_that_is_cancelled_leaves_the_path_as_it_is() {
    let mut page = ssh(&[], json!({ "dialog.selectFile": { "ok": null } }));
    to_sign_in(&mut page);
    page.click("ssh-signin-key-file");
    page.type_in("ssh-add-key-path", "/typed/by/hand");
    page.click("ssh-add-key-choose");
    assert_eq!(value(&page, "ssh-add-key-path"), "/typed/by/hand");
    assert!(!is_there(&page, "ssh-add-error"));
}

#[test]
fn a_key_that_cannot_be_used_is_refused_with_the_reason() {
    let refused = "That key has a passphrase, and Kangentic never asks for one.";
    let mut page = ssh(&[], json!({ "ssh.checkKeyFile": { "error": refused } }));
    to_sign_in(&mut page);
    page.click("ssh-signin-key-file");
    page.type_in("ssh-add-key-path", "/typed/by/hand");
    page.click("ssh-add-key-choose");
    assert_eq!(text(&page, "ssh-add-error"), refused);
    assert_eq!(value(&page, "ssh-add-key-path"), "");
    assert!(page.get("ssh-add-submit").is_disabled());
}

#[test]
fn a_file_chosen_after_cancel_lands_nowhere() {
    let mut page = ssh(&[], json!({}));
    to_sign_in(&mut page);
    page.click("ssh-signin-key-file");
    hold(&page, "dialog.selectFile");
    page.click("ssh-add-key-choose");
    page.click("ssh-add-cancel");
    assert!(!is_there(&page, "ssh-add-panel"));
    did(&page);
    release(
        &mut page,
        "dialog.selectFile",
        json!("C:\\Users\\dev\\.ssh\\id_stale"),
    );
    assert!(did(&page).is_empty());

    to_sign_in(&mut page);
    // The form starts over, with the sign-in too.
    assert!(page.is_checked("ssh-signin-config"));
    page.click("ssh-signin-key-file");
    assert_eq!(value(&page, "ssh-add-key-path"), "");
    assert!(page.get("ssh-add-submit").is_disabled());
}

#[test]
fn a_host_out_of_reach_keeps_the_form_with_the_reason() {
    let reason = "ssh: connect to host lab port 22: Connection timed out";
    let mut page = ssh(&[], json!({ "ssh.probeHostKey": { "error": reason } }));
    fill_details(&mut page, "Lab", "lab");
    page.click("ssh-add-continue");
    assert!(text(&page, "ssh-add-error").contains("Connection timed out"));
    assert_eq!(value(&page, "ssh-add-name"), "Lab");
    assert!(!is_there(&page, "ssh-add-trust"));
}

#[test]
fn a_key_that_comes_after_cancel_lands_nowhere() {
    let mut page = ssh(&[], json!({}));
    hold(&page, "ssh.probeHostKey");
    fill_details(&mut page, "Slow", "slow");
    page.click("ssh-add-continue");
    page.click("ssh-add-cancel");
    assert!(!is_there(&page, "ssh-add-panel"));
    release(&mut page, "ssh.probeHostKey", probe(NEW_KEY));
    assert!(!is_there(&page, "ssh-add-panel") && !is_there(&page, "ssh-add-trust"));
    assert!(is_there(&page, "ssh-add-host"));
    // Nor in a form that was opened since.
    page.click("ssh-add-host");
    assert!(!is_there(&page, "ssh-add-trust"));
}

#[test]
fn an_address_is_locked_while_its_key_is_read() {
    let mut page = ssh(&[host(json!({}))], json!({}));
    hold(&page, "ssh.probeHostKey");
    fill_details(&mut page, "Slow", "slow");
    assert!(!is_read_only(&page, ADD_ADDRESS));
    page.click("ssh-add-continue");
    assert!(is_read_only(&page, ADD_ADDRESS));
    assert!(page.get("ssh-add-continue").is_disabled());
    release(&mut page, "ssh.probeHostKey", probe(NEW_KEY));
    page.click("ssh-add-cancel");

    page.click("ssh-host-edit");
    page.type_in(EDIT_ADDRESS, "dev@lab2.example.test");
    assert!(!is_read_only(&page, EDIT_ADDRESS));
    page.click(SAVE);
    assert!(is_read_only(&page, EDIT_ADDRESS));
    release(&mut page, "ssh.probeHostKey", probe(NEW_KEY));
    assert!(!is_read_only(&page, EDIT_ADDRESS));
}

#[test]
fn a_refused_add_drops_the_password_and_keeps_the_rest() {
    let refused = json!({ "ssh.addHost": { "error": "Permission denied (password)." } });
    let mut page = ssh(&[], refused);
    to_sign_in(&mut page);
    page.click("ssh-signin-password");
    assert!(page.get("ssh-add-submit").is_disabled());
    page.type_in("ssh-add-password", "wrong");
    did(&page);
    page.press("ssh-add-password", "Enter");
    let sign_in = json!({ "method": "create-key", "password": "wrong" });
    assert_eq!(did(&page)[0][1][0]["signIn"], sign_in);
    assert_eq!(
        text(&page, "ssh-add-error"),
        "Permission denied (password)."
    );
    assert_eq!(value(&page, "ssh-add-password"), "");
    assert!(page.is_checked("ssh-signin-password"));
    assert!(!is_there(&page, "ssh-host-row"));
    // Enter does nothing without a password.
    page.press("ssh-add-password", "Enter");
    assert!(did(&page).is_empty());
}

#[test]
fn a_host_out_of_reach_says_why_and_can_be_reached_again() {
    let reason = "ssh: connect to host lab port 22: Connection timed out";
    let mut page = ssh(&[unreachable(reason, 2)], json!({}));
    assert_eq!(text(&page, "ssh-host-connection"), "Unreachable");
    assert!(text(&page, "ssh-host-error").contains("Connection timed out"));
    assert_eq!(text(&page, "ssh-host-project-count"), "2 projects");
    assert!(!is_there(&page, "ssh-host-trust-new-key"));
    answer(&page, &[host(json!({}))], json!({}));
    page.click("ssh-host-reconnect");
    assert_eq!(did(&page), [json!(["ssh.reconnectHost", ["h1"]])]);
    assert_eq!(text(&page, "ssh-host-connection"), "Connected");
    assert!(!is_there(&page, "ssh-host-reconnect") && !is_there(&page, "ssh-host-error"));
}

#[test]
fn a_failed_action_says_so_on_its_row_until_the_next() {
    let refused = json!({ "ssh.reconnectHost": { "error": "no route to host" } });
    let mut page = ssh(&[unreachable("gone", 0)], refused);
    page.click("ssh-host-reconnect");
    assert_eq!(text(&page, "ssh-host-row-error"), "No route to host");
    page.click("ssh-host-edit");
    assert!(!is_there(&page, "ssh-host-row-error"));
}

#[test]
fn a_new_key_is_trusted_only_when_the_user_says_so() {
    let mut page = ssh(&[changed_key()], json!({}));
    page.click("ssh-host-trust-new-key");
    assert_eq!(did(&page), [json!(["ssh.probeChangedKey", ["h1"]])]);
    assert!(text(&page, "ssh-trust-new-key").contains("New host key"));
    assert_eq!(text(&page, "ssh-trust-previous-fingerprint"), OLD_KEY);
    assert_eq!(text(&page, "ssh-trust-new-fingerprint"), NEW_KEY);
    page.click("ssh-trust-new-key-cancel");
    assert!(!is_there(&page, "ssh-trust-new-key"));
    assert!(did(&page).is_empty());

    page.click("ssh-host-trust-new-key");
    did(&page);
    page.click("ssh-trust-new-key-confirm");
    assert_eq!(did(&page), [json!(["ssh.trustNewKey", ["h1", NEW_KEY]])]);
    assert!(!is_there(&page, "ssh-trust-new-key"));
}

#[test]
fn a_new_key_is_trusted_once_however_often_it_is_confirmed() {
    let mut page = ssh(&[changed_key()], json!({}));
    hold(&page, "ssh.trustNewKey");
    page.click("ssh-host-trust-new-key");
    did(&page);
    page.click("ssh-trust-new-key-confirm");
    assert!(page.get("ssh-trust-new-key-confirm").is_disabled());
    page.click("ssh-trust-new-key-confirm");
    assert_eq!(did(&page), [json!(["ssh.trustNewKey", ["h1", NEW_KEY]])]);
    release(&mut page, "ssh.trustNewKey", host(json!({})));
    assert!(!is_there(&page, "ssh-trust-new-key"));
}

#[test]
fn a_new_key_that_cannot_be_read_opens_no_dialog() {
    let refused = json!({ "ssh.probeChangedKey": { "error": "ssh-keyscan: connection refused" } });
    let mut page = ssh(&[changed_key()], refused);
    page.click("ssh-host-trust-new-key");
    assert!(text(&page, "ssh-host-row-error").contains("connection refused"));
    assert!(!is_there(&page, "ssh-trust-new-key"));
}

#[test]
fn a_new_key_that_cannot_be_trusted_closes_the_dialog() {
    let refused = json!({ "ssh.trustNewKey": { "error": "The host key changed again." } });
    let mut page = ssh(&[changed_key()], refused);
    page.click("ssh-host-trust-new-key");
    page.click("ssh-trust-new-key-confirm");
    assert!(text(&page, "ssh-host-row-error").contains("changed again"));
    assert!(!is_there(&page, "ssh-trust-new-key"));
}

#[test]
fn the_key_before_is_left_out_when_it_is_not_known() {
    let unknown = with(probe(NEW_KEY), json!({ "previousFingerprint": null }));
    let mut page = ssh(
        &[changed_key()],
        json!({ "ssh.probeChangedKey": { "ok": unknown } }),
    );
    page.click("ssh-host-trust-new-key");
    assert!(is_there(&page, "ssh-trust-new-fingerprint"));
    assert!(!is_there(&page, "ssh-trust-previous-fingerprint"));
}

#[test]
fn removing_a_host_asks_first() {
    let mut page = ssh(&[host(json!({}))], json!({}));
    page.click("ssh-host-remove");
    let question = "Removing \"Lab\" forgets the connection, and nothing is deleted.";
    assert!(page.elements()[0].text.contains(question));
    page.click("ssh-remove-host-confirm-cancel");
    assert!(!is_there(&page, "ssh-remove-host-confirm-confirm"));
    assert!(did(&page).is_empty());

    answer(&page, &[], json!({}));
    page.click("ssh-host-remove");
    page.click("ssh-remove-host-confirm-confirm");
    assert_eq!(did(&page), [json!(["ssh.removeHost", ["h1"]])]);
    assert!(!is_there(&page, "ssh-host-row"));
}

#[test]
fn the_data_of_a_host_is_cleared_with_its_projects_named() {
    let left = json!({ "foldersLeft": [{ "path": "C:\\Users\\dev\\left", "reported": true }] });
    let clears = json!({ "ssh.clearHostData": { "ok": left } });
    let mut state = open_project();
    state["projects"][1]["remote"] = json!({ "hostId": "h1", "path": "/home/dev/beta" });
    let hosts = [host(json!({ "projectCount": 1 }))];
    let list = json!({ "projects.list": { "ok": state["projects"] } });
    let mut page = TabPage::open("ssh", state, answers(&hosts, with(clears, list)));
    page.asked();
    page.click("ssh-host-clear-data");
    assert_eq!(text(&page, "ssh-clear-data-projects"), "Beta/home/dev/beta");
    assert!(
        page.elements()[0]
            .text
            .contains("Stop the running agents of this project")
    );
    page.click("ssh-clear-data-confirm-confirm");
    assert_eq!(did(&page), [json!(["ssh.clearHostData", ["h1"]])]);
    let (title, message) = (
        "Couldn't delete project folder",
        "C:\\Users\\dev\\left is still on disk.",
    );
    assert_eq!(page.toasts(), [json!(["error", title, message])]);
    page.inside(|tabs| {
        let toasts = tabs.app.toasts.get();
        let toast = toasts.toasts.first().expect("a toast");
        assert!(toast.persistent && toast.reported);
        toast.on_open.as_ref().expect("a folder to show").run();
    });
    assert_eq!(
        did(&page),
        [json!(["shell.showItemInFolder", ["C:\\Users\\dev\\left"]])]
    );
}

#[test]
fn a_connected_host_says_what_its_program_is() {
    let line = |answer: Value| {
        let page = ssh(&[host(json!({}))], answer);
        let [version, sessions] =
            ["ssh-host-program-version", "ssh-host-program-sessions"].map(|name| text(&page, name));
        (version, sessions)
    };
    let said = |version: &str, sessions: &str| (version.to_owned(), sessions.to_owned());
    assert_eq!(
        line(json!({})),
        said("Program 0.53.0", "2 terminals running")
    );
    assert_eq!(
        line(program(Some("0.52.0"), 1)),
        said("Program 0.52.0 (this app is 0.53.0)", "1 terminal running")
    );
    assert_eq!(
        line(program(None, 0)),
        said("Program version unknown", "0 terminals running")
    );
}

#[test]
fn a_host_that_cannot_answer_has_no_program_line() {
    let page = ssh(&[unreachable("gone", 0)], json!({}));
    assert!(!is_there(&page, "ssh-host-program"));
    let refused = json!({ "ssh.hostProgram": { "error": "gone" } });
    let page = ssh(&[host(json!({}))], refused);
    assert!(!is_there(&page, "ssh-host-program"));
}

#[test]
fn an_address_is_suggested_from_the_ssh_config() {
    let suggestion = "ssh-add-destination-suggestion";
    let mut page = ssh(&[], json!({}));
    page.click("ssh-add-host");
    page.enter(ADD_ADDRESS);
    assert!(!is_there(&page, suggestion));
    page.type_in(ADD_ADDRESS, "b");
    assert_eq!(text(&page, suggestion), "build-boxdev@build.example.test");
    page.click(suggestion);
    assert_eq!(value(&page, ADD_ADDRESS), "build-box");
    assert!(!is_there(&page, suggestion));

    page.type_in("ssh-add-name", "Lab");
    page.type_in(ADD_ADDRESS, "g");
    assert!(is_there(&page, "ssh-add-destination-suggestion@1"));
    did(&page);
    for key in ["ArrowDown", "ArrowDown", "ArrowUp", "Enter"] {
        page.press(ADD_ADDRESS, key);
    }
    assert_eq!(value(&page, ADD_ADDRESS), "gpu-rig");
    assert!(did(&page).is_empty() && !is_there(&page, "ssh-add-trust"));
    page.type_in(ADD_ADDRESS, ADDRESS);
    assert!(!is_there(&page, suggestion));
    // With no list open, Enter goes on.
    page.press(ADD_ADDRESS, "Enter");
    assert!(is_there(&page, "ssh-add-fingerprint"));

    let mut page = ssh(&[], json!({ "ssh.listConfigHosts": { "ok": [] } }));
    page.click("ssh-add-host");
    page.enter(ADD_ADDRESS);
    page.type_in(ADD_ADDRESS, "b");
    assert!(!is_there(&page, suggestion));
}

#[test]
fn a_new_name_is_saved_at_once() {
    let mut page = editing(json!({}));
    assert!(!is_there(&page, "ssh-host-name"));
    page.type_in("ssh-edit-name", " Build server ");
    assert_eq!(text(&page, SAVE), "Save");
    let mut renamed = host(json!({}));
    renamed["host"]["name"] = json!("Build server");
    answer(&page, &[renamed], json!({}));
    page.press("ssh-edit-name", "Enter");
    let input = json!({ "name": "Build server", "destination": ADDRESS });
    assert_eq!(did(&page), [update(input)]);
    assert!(!is_there(&page, "ssh-edit-form"));
    assert_eq!(text(&page, "ssh-host-name"), "Build server");
}

#[test]
fn a_new_address_is_saved_once_its_key_is_trusted() {
    let mut page = editing(json!({}));
    page.type_in(EDIT_ADDRESS, "dev@lab2.example.test");
    assert_eq!(text(&page, SAVE), "Continue");
    page.press(EDIT_ADDRESS, "Enter");
    assert_eq!(
        did(&page),
        [json!(["ssh.probeHostKey", ["dev@lab2.example.test"]])]
    );
    assert_eq!(text(&page, "ssh-edit-fingerprint"), NEW_KEY);
    assert_eq!(text(&page, SAVE), "Trust this key and save");
    page.press(EDIT_ADDRESS, "Enter");
    let input = json!({
        "name": "Lab", "destination": "dev@lab2.example.test", "expectedFingerprint": NEW_KEY,
    });
    assert_eq!(did(&page), [update(input)]);
    assert!(!is_there(&page, "ssh-edit-form"));
}

#[test]
fn the_key_is_asked_for_again_when_the_address_is_typed_over() {
    let mut page = editing(json!({}));
    page.type_in(EDIT_ADDRESS, "dev@lab2.example.test");
    page.click(SAVE);
    assert!(is_there(&page, "ssh-edit-trust"));
    page.type_in(EDIT_ADDRESS, "dev@lab3.example.test");
    assert!(!is_there(&page, "ssh-edit-trust"));
    assert_eq!(text(&page, SAVE), "Continue");
}

#[test]
fn an_edit_that_is_left_saves_nothing() {
    let mut page = editing(json!({}));
    page.type_in("ssh-edit-name", "Discarded");
    page.click("ssh-edit-cancel");
    assert!(!is_there(&page, "ssh-edit-form"));
    assert_eq!(text(&page, "ssh-host-name"), "Lab");
    page.click("ssh-host-edit");
    assert_eq!(value(&page, "ssh-edit-name"), "Lab");
    page.type_in("ssh-edit-name", "  ");
    assert!(page.get(SAVE).is_disabled());
    page.press("ssh-edit-name", "Enter");
    assert!(did(&page).is_empty());
}

#[test]
fn a_key_of_the_app_does_not_go_with_a_new_address() {
    let mut own = host(json!({}));
    own["host"]["key_created"] = json!(true);
    let mut page = ssh(&[own], json!({}));
    page.click("ssh-host-edit");
    page.type_in(EDIT_ADDRESS, "dev@lab2.example.test");
    assert!(is_there(&page, "ssh-edit-needs-signin"));
    assert!(page.get(SAVE).is_disabled());
    page.click("ssh-edit-signin-password");
    assert!(page.get(SAVE).is_disabled());
    page.type_in("ssh-edit-password", "pw");
    assert!(!is_there(&page, "ssh-edit-needs-signin"));
    assert!(!page.get(SAVE).is_disabled());
}

#[test]
fn a_refused_edit_keeps_the_form_and_drops_the_password() {
    let refused =
        json!({ "ssh.updateHost": { "error": "Stop the terminals running on this host first." } });
    let mut page = editing(refused);
    page.click("ssh-edit-signin-password");
    page.type_in("ssh-edit-password", "wrong");
    page.click(SAVE);
    let input = json!({
        "name": "Lab", "destination": ADDRESS, "signIn": { "method": "create-key", "password": "wrong" },
    });
    assert_eq!(did(&page), [update(input)]);
    assert!(text(&page, "ssh-edit-error").contains("Stop the terminals"));
    assert_eq!(value(&page, "ssh-edit-password"), "");
}

#[test]
fn an_edit_takes_a_key_file_too() {
    let mut page = editing(json!({}));
    page.click("ssh-edit-signin-key-file");
    assert!(page.get(SAVE).is_disabled());
    page.click("ssh-edit-key-choose");
    assert_eq!(value(&page, "ssh-edit-key-path"), KEY_FILE);
    answer(
        &page,
        &[],
        json!({ "ssh.checkKeyFile": { "error": "not a key" } }),
    );
    page.click("ssh-edit-key-choose");
    assert_eq!(value(&page, "ssh-edit-key-path"), "");
    assert_eq!(text(&page, "ssh-edit-error"), "Not a key");
}

#[test]
fn what_comes_after_cancel_does_not_touch_the_next_form() {
    // A host that is added late.
    let mut page = ssh(&[], json!({}));
    to_sign_in(&mut page);
    hold(&page, "ssh.addHost");
    page.click("ssh-add-submit");
    page.click("ssh-add-cancel");
    fill_details(&mut page, "Next", "next");
    release(&mut page, "ssh.addHost", host(json!({})));
    assert_eq!(value(&page, "ssh-add-name"), "Next");
    assert!(!page.get("ssh-add-continue").is_disabled());

    // One that is refused late.
    let mut page = ssh(&[], json!({}));
    to_sign_in(&mut page);
    hold(&page, "ssh.addHost");
    page.click("ssh-add-submit");
    page.click("ssh-add-cancel");
    fill_details(&mut page, "Next", "next");
    page.inside(|tabs| tabs.main.refuse("ssh.addHost", "Permission denied."));
    assert!(!is_there(&page, "ssh-add-error"));

    // A key file that is checked late.
    let mut page = ssh(&[], json!({}));
    to_sign_in(&mut page);
    page.click("ssh-signin-key-file");
    hold(&page, "ssh.checkKeyFile");
    page.click("ssh-add-key-choose");
    page.click("ssh-add-cancel");
    to_sign_in(&mut page);
    page.click("ssh-signin-key-file");
    release(&mut page, "ssh.checkKeyFile", Value::Null);
    assert_eq!(value(&page, "ssh-add-key-path"), "");
}

#[test]
fn a_new_address_out_of_reach_keeps_the_edit() {
    let mut page = editing(json!({ "ssh.probeHostKey": { "error": "no route to host" } }));
    page.click("ssh-edit-signin-password");
    page.type_in("ssh-edit-password", "pw");
    page.type_in(EDIT_ADDRESS, "dev@lab2.example.test");
    page.click(SAVE);
    assert_eq!(text(&page, "ssh-edit-error"), "No route to host");
    assert_eq!(value(&page, "ssh-edit-password"), "");
    assert_eq!(value(&page, EDIT_ADDRESS), "dev@lab2.example.test");
    assert!(!is_there(&page, "ssh-edit-trust"));
}

#[test]
fn an_edit_sends_how_to_sign_in_only_when_it_was_chosen() {
    let mut page = editing(json!({}));
    page.click("ssh-edit-signin-config");
    page.click(SAVE);
    let input = json!({ "name": "Lab", "destination": ADDRESS, "signIn": { "method": "config" } });
    assert_eq!(did(&page), [update(input)]);

    let mut page = editing(json!({}));
    page.click("ssh-edit-signin-key-file");
    page.type_in("ssh-edit-key-path", " /home/dev/.ssh/id ");
    page.click(SAVE);
    let sign_in = json!({ "method": "key-file", "keyFilePath": "/home/dev/.ssh/id" });
    let input = json!({ "name": "Lab", "destination": ADDRESS, "signIn": sign_in });
    assert_eq!(did(&page), [update(input)]);
}

#[test]
fn a_host_that_cannot_be_removed_or_cleared_says_so_on_its_row() {
    for (button, confirm, question) in [
        (
            "ssh-host-remove",
            "ssh-remove-host-confirm-confirm",
            "ssh.removeHost",
        ),
        (
            "ssh-host-clear-data",
            "ssh-clear-data-confirm-confirm",
            "ssh.clearHostData",
        ),
    ] {
        let hosts = [host(json!({ "projectCount": 1 }))];
        let mut page = ssh(&hosts, json!({ question: { "error": "the disk is full" } }));
        page.click(button);
        page.click(confirm);
        assert_eq!(text(&page, "ssh-host-row-error"), "The disk is full");
        assert!(!is_there(&page, confirm));
    }
}

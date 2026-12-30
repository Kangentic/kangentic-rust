//! The phones that are paired: what a row says, the dialog Edit phone, what each phone may do, and taking a phone out.
use serde_json::{Value, json};

use super::pairing::pair_device;
use super::{close_settings, hosted_tab, open_tab, page_with};
use crate::app::WINDOW_FLOOR;
use crate::counted::present;
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::Page;

/// How many rights there are, which is what Full control gives.
const ALL_RIGHTS: usize = 14;
const CONNECTING: &str = "Connecting\u{2026}";
const RECONNECTING: &str = "Reconnecting\u{2026}";

/// The row of the phone with this in it.
pub fn phone(page: &Page, name: &str) -> Locator {
    page.locator("li").having_text(name)
}

/// The row of the phone whose name begins with this. "Reconnecting Device" has the other's name in it.
fn phone_named(page: &Page, name: &str) -> Locator {
    page.locator("li")
        .having_text(pattern(&format!("^{name}"), ""))
}

fn connection(row: &Locator) -> Locator {
    row.get_by_test_id("mobile-device-connection")
}

fn since(row: &Locator) -> Locator {
    row.get_by_test_id("mobile-device-connection-since")
}

/// One of the levels `view`, `full` and `custom` on the row.
fn level(row: &Locator, name: &str) -> Locator {
    row.get_by_test_id(&format!("mobile-device-access-{name}"))
}

#[track_caller]
fn expect_level(row: &Locator, name: &str) {
    expect(row).to_have_attribute("data-access-level", name);
}

#[track_caller]
fn expect_lit(level: &Locator) {
    expect(level).to_have_attribute("data-selected", "true");
}

fn permission_count(row: &Locator) -> Locator {
    row.get_by_test_id("mobile-device-permission-count")
}

fn dialog(page: &Page) -> Locator {
    page.get_by_test_id("edit-phone-dialog")
}

/// A part of the dialog Edit phone, such as `save`.
fn part(page: &Page, name: &str) -> Locator {
    dialog(page).get_by_test_id(&format!("edit-phone-{name}"))
}

/// Opens the dialog Edit phone by the pencil.
#[track_caller]
fn edit(row: &Locator) {
    row.get_by_test_id("mobile-device-edit").click();
}

#[track_caller]
fn expect_closed(page: &Page) {
    expect(&dialog(page)).to_have_count(0);
}

#[track_caller]
fn expect_switch(switch: &Locator, is_on: bool) {
    expect(switch).to_have_attribute("aria-checked", is_on.to_string());
}

/// The question before a phone is taken out.
fn question(page: &Page) -> Locator {
    page.locator(r#"h3:has-text("Revoke device")"#)
        .locator(r#"xpath=ancestor::*[contains(@class, "z-[60]")][1]"#)
}

#[track_caller]
fn ask_to_revoke(page: &Page, name: &str) {
    phone(page, name)
        .get_by_test_id("mobile-device-revoke")
        .click();
    expect(&question(page)).to_be_visible();
}

#[track_caller]
pub fn revoke_device(page: &Page, name: &str) {
    ask_to_revoke(page, name);
    question(page)
        .get_by_role(&Role::exactly("button", "Revoke"))
        .click();
    expect(&phone(page, name)).to_have_count(0);
}

/// The tab with this phone paired.
#[track_caller]
fn tab_with_phone(name: &str) -> Page {
    let page = hosted_tab();
    pair_device(&page, name);
    page
}

#[track_caller]
fn revoke_and_close(page: &Page, name: &str) {
    revoke_device(page, name);
    close_settings(page);
}

/// Notes each new name, and counts each change of rights.
#[track_caller]
fn watch_changes(page: &Page) {
    page.evaluate(
        "() => {
          const { mobile } = window.electronAPI;
          const { renameDevice, setDeviceCapabilities } = mobile;
          window.__renames = [];
          window.__capabilityCalls = 0;
          mobile.renameDevice = (deviceId, name) => {
            window.__renames.push(name);
            return renameDevice(deviceId, name);
          };
          mobile.setDeviceCapabilities = (deviceId, capabilities) => {
            window.__capabilityCalls += 1;
            return setDeviceCapabilities(deviceId, capabilities);
          };
        }",
    );
}

/// The core refuses each call of this function.
#[track_caller]
fn refuse(page: &Page, function: &str) {
    page.evaluate_with(
        "(name) => { window.electronAPI.mobile[name] = () => Promise.reject(new Error('stub rejection')); }",
        function,
    );
}

/// The rights that the core has for this phone, by the alphabet.
#[track_caller]
fn rights_of(page: &Page, name: &str) -> Vec<String> {
    page.read(
        "async (name) => {
          const devices = await window.electronAPI.mobile.listDevices();
          return (devices.find((device) => device.displayName === name)?.capabilities ?? []).slice().sort();
        }",
        name,
    )
}

fn device(id: &str, name: &str, state: &str) -> Value {
    json!({
        "deviceId": id, "displayName": name, "capabilities": [], "pairedAt": "2026-01-01T00:00:00.000Z",
        "connectionState": state, "connectionStateSince": null,
    })
}

/// The tab with these phones in the list.
#[track_caller]
fn tab_with_devices(devices: &[Value]) -> Page {
    let page = page_with(json!({}));
    page.evaluate_with(
        "(devices) => { window.__mockMobileDevices = devices; }",
        devices,
    );
    open_tab(&page);
    page
}

pub fn list() {
    let mut seeded = device(
        "a1b2c3d4e5f60789fedcba9876543210",
        "Seeded iPhone",
        "connected",
    );
    seeded["connectionStateSince"] = json!("2026-01-02T15:17:00.000Z");
    let mut of_the_rig = device(&"a".repeat(64), "Dev phone", "connected");
    of_the_rig["addedByDevRig"] = json!(true);
    let mut of_a_user = device(&"b".repeat(64), "Pixel 9", "offline");
    of_a_user["addedByDevRig"] = json!(false);
    let page = tab_with_devices(&[
        seeded,
        device(
            "b1b2c3d4e5f60789fedcba9876543210",
            "Fresh iPhone",
            "connecting",
        ),
        device("idle-device-1", "Idle Device", "idle"),
        device("connecting-device-1", "Connecting Device", "connecting"),
        device(
            "reconnecting-device-1",
            "Reconnecting Device",
            "reconnecting",
        ),
        device("closed-device-1", "Closed Device", "closed"),
        device("offline-device-1", "Offline Device", "offline"),
        of_the_rig,
        of_a_user,
    ]);

    let row = phone(&page, "Seeded iPhone");
    expect(&row).to_be_visible();
    expect(&row.get_by_test_id("mobile-device-fingerprint")).to_have_text("a1b2 c3d4 e5f6 0789");
    expect(&connection(&row)).to_contain_text("Connected");
    // Each language writes a time its own way.
    expect(&since(&row)).to_contain_text("since");
    expect(&since(&row)).to_have_accessible_description(pattern(".+", ""));
    expect(&row).to_contain_text("Paired");

    let row = phone(&page, "Fresh iPhone");
    expect(&connection(&row)).to_contain_text("Connecting");
    expect(&since(&row)).to_have_count(0);

    // No connection is no error.
    let row = phone(&page, "Idle Device");
    expect(&row).to_be_visible();
    expect(&connection(&row)).to_have_count(0);

    let connecting = connection(&phone_named(&page, "Connecting Device"));
    expect(&connecting).to_contain_text(CONNECTING);
    expect(&connecting).to_have_class(pattern("text-amber-400", ""));
    let reconnecting = connection(&phone_named(&page, "Reconnecting Device"));
    expect(&reconnecting).to_contain_text(RECONNECTING);
    expect(&reconnecting).not().to_contain_text(CONNECTING);
    expect(&reconnecting).to_have_class(pattern("text-amber-400", ""));

    let closed = connection(&phone(&page, "Closed Device"));
    expect(&closed).to_be_visible();
    expect(&closed).to_contain_text("Disconnected");
    expect(&closed).to_have_class(pattern("text-danger", ""));

    // The relay is there and the phone is not, which can stay so for days.
    let offline = connection(&phone(&page, "Offline Device"));
    expect(&offline).to_be_visible();
    expect(&offline).to_contain_text("Offline");
    expect(&offline).to_have_class(pattern("text-fg-faint", ""));
    expect(&offline).not().to_contain_text(RECONNECTING);

    let badge = |name| phone(&page, name).get_by_test_id("mobile-device-dev-badge");
    expect(&badge("Dev phone")).to_be_visible();
    expect(&badge("Pixel 9")).to_have_count(0);

    // Whoever has paired a phone still wants the docs, and the app for the next one.
    expect(&page.get_by_test_id("mobile-get-app")).to_be_visible();
    expect(&page.get_by_test_id("mobile-get-app-docs-link")).to_be_visible();
    close_settings(&page);
}

/// The state of all phones together is the same before and after, so that one alone would tell nobody.
pub fn connects_later() {
    let page = tab_with_devices(&[
        device("steady-device-1", "Steady Device", "connected"),
        device("joining-device-1", "Joining Device", "connecting"),
    ]);
    let joining = connection(&phone_named(&page, "Joining Device"));
    expect(&joining).to_contain_text(CONNECTING);
    page.evaluate(
        "() => {
          window.__mockMobileDevices[1].connectionState = 'connected';
          window.__mockFireMobileStateChanged();
        }",
    );
    expect(&joining).to_contain_text("Connected");
    expect(&joining).not().to_contain_text(CONNECTING);
    expect(&connection(&phone_named(&page, "Steady Device"))).to_contain_text("Connected");
    close_settings(&page);
}

pub fn renames() {
    let page = tab_with_phone("Rename Target Device");
    watch_changes(&page);

    edit(&phone(&page, "Rename Target Device"));
    part(&page, "name").fill("   ");
    part(&page, "save").click();
    expect_closed(&page);
    expect(&phone(&page, "Rename Target Device")).to_be_visible();
    assert_eq!(page.evaluate("() => window.__renames.length"), 0);

    edit(&phone(&page, "Rename Target Device"));
    expect(&dialog(&page)).to_be_visible();
    expect_lit(&part(&page, "access-full"));
    part(&page, "name").fill("Renamed Device");
    part(&page, "save").click();
    expect_closed(&page);
    expect(&phone(&page, "Renamed Device")).to_be_visible();
    poll(|| {
        page.evaluate(
            "async () => {
              const devices = await window.electronAPI.mobile.listDevices();
              return devices.some((device) => device.displayName === 'Renamed Device');
            }",
        )
    })
    .to_be(true);
    let calls = page.evaluate("() => [window.__renames, window.__capabilityCalls]");
    assert_eq!(calls, json!([["Renamed Device"], 0]));

    edit(&phone(&page, "Renamed Device"));
    part(&page, "name").fill("Enter Saved Device");
    part(&page, "name").press("Enter");
    expect_closed(&page);
    expect(&phone(&page, "Enter Saved Device")).to_be_visible();
    revoke_and_close(&page, "Enter Saved Device");
}

/// One Escape closes the dialog alone, and not the settings below it.
pub fn escape() {
    let name = "Escape Target Device";
    let page = tab_with_phone(name);
    let row = phone(&page, name);
    edit(&row);
    part(&page, "name").fill("Should Not Be Saved");
    part(&page, "permission-move-task").click();
    page.press("Escape");
    expect_closed(&page);

    edit(&row);
    expect(&part(&page, "name")).to_have_value(name);
    expect_switch(&part(&page, "permission-move-task"), true);
    page.press("Escape");
    expect_closed(&page);
    expect(&page.locator(r#"h2:has-text("Settings")"#)).to_be_visible();
    let saved = page.evaluate_with(
        "async (name) => {
          const devices = await window.electronAPI.mobile.listDevices();
          const device = devices.find((one) => one.displayName === name);
          return device ? [device.capabilities.length, device.accessLevel] : null;
        }",
        name,
    );
    assert_eq!(saved, json!([ALL_RIGHTS, "full"]));
    revoke_and_close(&page, name);
}

pub fn levels_on_the_tile() {
    let name = "Preset Target Device";
    let page = tab_with_phone(name);
    watch_changes(&page);
    let row = phone(&page, name);
    expect_level(&row, "full");
    expect_lit(&level(&row, "full"));
    level(&row, "full").click();

    // This one is counted, so the click before it was not.
    level(&row, "view").click();
    expect_level(&row, "view");
    assert_eq!(page.evaluate("() => window.__capabilityCalls"), 1);
    assert_eq!(
        rights_of(&page, name),
        [
            "board-tool-read",
            "read-board",
            "read-diff",
            "read-stream",
            "register-push"
        ]
    );
    // Only Custom has a count.
    expect(&permission_count(&row)).to_have_count(0);

    level(&row, "full").click();
    expect_level(&row, "full");
    poll(|| rights_of(&page, name).len()).to_be(ALL_RIGHTS);
    revoke_and_close(&page, name);
}

pub fn refused_level() {
    let name = "Tile Reject Device";
    let page = tab_with_phone(name);
    refuse(&page, "setDeviceCapabilities");
    let row = phone(&page, name);
    level(&row, "view").click();
    expect(&page.get_by_text("Couldn't change permissions")).to_be_visible();
    expect_level(&row, "full");
    revoke_and_close(&page, name);
}

pub fn refused_save() {
    let name = "Save Reject Device";
    let page = tab_with_phone(name);
    refuse(&page, "renameDevice");
    edit(&phone(&page, name));
    part(&page, "name").fill("Renamed Reject Device");
    part(&page, "save").click();
    expect(&page.get_by_text("Couldn't save phone")).to_be_visible();
    expect(&dialog(&page)).to_be_visible();
    expect(&part(&page, "save")).to_be_enabled();
    part(&page, "cancel").click();
    expect_closed(&page);
    revoke_and_close(&page, name);
}

pub fn custom() {
    let name = "Custom Save Device";
    let page = tab_with_phone(name);
    let row = phone(&page, name);
    let of_view = part(&page, "count-view");
    let of_control = part(&page, "count-control");
    let view_switch = part(&page, "section-toggle-view");

    // All is on still. Custom is lit because it was asked for.
    level(&row, "custom").click();
    expect(&dialog(&page)).to_be_visible();
    expect_lit(&part(&page, "access-custom"));
    expect(&of_view).to_have_text("5/5");
    expect(&of_control).to_have_text("9/9");
    part(&page, "cancel").click();
    expect_closed(&page);
    expect_level(&row, "full");
    expect_lit(&level(&row, "full"));

    // Without all of Control it is just what View only gives.
    level(&row, "custom").click();
    part(&page, "section-toggle-control").click();
    expect(&of_control).to_have_text("0/9");
    expect_switch(&part(&page, "permission-send-user-message"), false);
    expect_lit(&part(&page, "access-view"));
    expect_switch(&view_switch, true);

    part(&page, "permission-read-diff").click();
    expect(&of_view).to_have_text("4/5");
    expect_switch(&view_switch, false);
    expect_lit(&part(&page, "access-custom"));
    part(&page, "save").click();
    expect_closed(&page);
    expect_level(&row, "custom");
    expect(&permission_count(&row)).to_have_text(format!("4/{ALL_RIGHTS}"));

    // The level it has already opens the dialog too.
    level(&row, "custom").click();
    expect(&of_view).to_have_text("4/5");
    part(&page, "cancel").click();
    expect_closed(&page);
    revoke_and_close(&page, name);
}

pub fn smallest_window() {
    let name = "Floor Target Device";
    let page = page_with(json!({}));
    let (width, height) = WINDOW_FLOOR;
    page.set_viewport_size(width, height);
    open_tab(&page);
    pair_device(&page, name);
    edit(&phone(&page, name));
    expect(&dialog(&page)).to_be_visible();
    let save = present(part(&page, "save").try_bounding_box(), "place of Save");
    assert!(save.bottom() <= f64::from(height), "{save:?}");
    let scrolls = part(&page, "section-control").evaluate(
        "(section) => {
          const body = section.parentElement;
          return body !== null && body.scrollHeight > body.clientHeight;
        }",
    );
    assert_eq!(scrolls, true);
    part(&page, "cancel").click();
    expect_closed(&page);
    revoke_and_close(&page, name);
}

pub fn revoke() {
    let name = "Revoke Target Device";
    let page = tab_with_phone(name);
    ask_to_revoke(&page, name);
    expect(&question(&page)).to_contain_text(name);
    // Two phones can have one name, and never one key.
    expect(&question(&page)).to_contain_text(pattern(
        r"\([0-9a-f]{4} [0-9a-f]{4} [0-9a-f]{4} [0-9a-f]{4}\)",
        "",
    ));
    question(&page)
        .get_by_role(&Role::named("button", "Cancel"))
        .click();
    expect(&question(&page)).to_have_count(0);
    expect(&phone(&page, name)).to_be_visible();
    revoke_and_close(&page, name);
}

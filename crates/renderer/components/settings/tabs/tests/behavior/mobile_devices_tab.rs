//! The Mobile Devices tab: the cases of `mobile-devices-settings.spec.ts`. Where things stand, what Copy writes and what
//! Escape closes is seen in the walks, and which cards a search shows is of the panel.

use serde_json::{Value, json};

use super::driver::TabPage;
use super::shown_tabs::ShownTabs;
use super::{saved, with};

const START: &str = "mobile-pair-start";
const ADDRESS: &str = "mobile-relay-url-input";
const TEST: &str = "mobile-relay-test-connection";
const VERDICT: &str = "mobile-relay-test-result";
const URL_ERROR: &str = "mobile-relay-url-error";
const TEST_ERROR: &str = "mobile-relay-test-error";
const PIXEL: &str = "a1b2c3d4e5f60789fedcba9876543210";
const VIEW: [&str; 5] = [
    "read-stream",
    "read-board",
    "read-diff",
    "board-tool-read",
    "register-push",
];
const FULL: [&str; 14] = [
    "read-stream",
    "read-board",
    "read-diff",
    "send-user-message",
    "move-task",
    "answer-permission-prompt",
    "interactive-terminal",
    "board-tool-read",
    "board-tool-write",
    "register-push",
    "start-session",
    "pause-session",
    "command-terminal",
    "upload-attachment",
];

fn status() -> Value {
    json!({
        "enabled": true, "secureStorageAvailable": true, "identityFingerprint": null, "relayUrl": "",
        "pairedDeviceCount": 0, "pairingInProgress": false, "relayState": "idle",
    })
}

/// A phone with every permission, or with what `more` says.
fn phone(id: &str, name: &str, more: Value) -> Value {
    let base = json!({
        "deviceId": id, "displayName": name, "capabilities": FULL, "accessLevel": "full",
        "addedByDevRig": false, "pairedAt": "2026-01-01T12:00:00.000Z", "connectionState": "connected",
        "connectionStateSince": null,
    });
    with(base, more)
}

/// What main says, with `more` over it.
fn answers(phones: &[Value], more: Value) -> Value {
    let base = json!({
        "mobile.getStatus": { "ok": status() }, "mobile.listDevices": { "ok": phones },
        "mobile.startPairing": { "ok": { "qrUri": "kangentic-pair://mock", "expiresAt": "2026-11-02T09:10:00.000Z" } },
        "mobile.cancelPairing": { "ok": null }, "mobile.revokeDevice": { "ok": null },
        "mobile.renameDevice": { "ok": null }, "mobile.setDeviceCapabilities": { "ok": null },
    });
    let (Value::Object(mut base), Value::Object(more)) = (base, more) else {
        panic!("answers are objects");
    };
    base.extend(more);
    base.into()
}

fn mobile(bridge: Value, phones: &[Value], more: Value) -> TabPage {
    let bridge = with(json!({ "enabled": true }), bridge);
    let state = json!({ "isDev": true, "global": { "mobileBridge": bridge } });
    let page = TabPage::open("mobile", state, answers(phones, more));
    page.asked();
    page
}

fn with_phone(more: Value) -> TabPage {
    mobile(json!({}), &[phone(PIXEL, "Pixel 9", json!({}))], more)
}

/// Main says this from now on.
fn answer(page: &TabPage, phones: &[Value], more: Value) {
    let answers = serde_json::from_value(answers(phones, more)).expect("answers");
    page.tabs().main.answers.replace(answers);
}

fn push(page: &mut TabPage, name: &str, told: Value) {
    let state = json!({ "push": [[name, told]] });
    page.inside(|tabs: &ShownTabs| tabs.fill(&state));
}

/// What was asked, without the reads that come with every change.
fn did(page: &TabPage) -> Vec<Value> {
    let asked = page.asked().into_iter();
    asked
        .filter(|ask| ask[0] != "mobile.getStatus" && ask[0] != "mobile.listDevices")
        .collect()
}

fn value(page: &TabPage) -> String {
    page.get(ADDRESS)
        .attribute("value")
        .unwrap_or_default()
        .to_owned()
}

fn is_read_only(page: &TabPage) -> bool {
    page.get(ADDRESS)
        .attribute("readOnly")
        .is_some_and(|value| value != "false")
}

fn has_class(page: &TabPage, name: &str, class: &str) -> bool {
    let classes = page
        .get(name)
        .attribute("class")
        .unwrap_or_default()
        .to_owned();
    classes.split(' ').any(|known| known == class)
}

fn says(page: &TabPage, text: &str) -> bool {
    page.elements()[0].text.contains(text)
}

fn text(page: &TabPage, name: &str) -> String {
    page.get(name).text
}

fn unreachable(reason: &str) -> Value {
    json!({ "mobile.testRelay": { "ok": { "reachable": false, "reason": reason } } })
}

fn saved_bridge(bridge: Value) -> Value {
    saved(json!({ "mobileBridge": bridge }))
}

#[test]
fn with_the_bridge_off_only_the_two_links_are_there() {
    let mut page = mobile(
        json!({ "enabled": false, "relayMode": "custom" }),
        &[],
        json!({ "shell.openExternal": { "ok": null } }),
    );
    for name in [
        "mobile-relay-card",
        "mobile-phones-card",
        ADDRESS,
        "mobile-relay-mode",
        START,
    ] {
        assert!(page.find(name).is_none(), "{name}");
    }
    assert!(page.find("mobile-bridge-docs").is_some());
    page.click("mobile-get-app-docs-link");
    page.click("mobile-relay-docs-link");
    let opened = |url: &str| json!(["shell.openExternal", [url]]);
    assert_eq!(
        page.asked(),
        [
            opened("https://kangentic.com/mobile/"),
            opened("https://kangentic.com/relay/")
        ]
    );
}

#[test]
fn the_app_link_stays_when_a_phone_is_paired() {
    let page = with_phone(json!({}));
    assert!(page.find("mobile-get-app").is_some());
    assert!(page.find("mobile-get-app-docs-link").is_some());
}

#[test]
fn the_switch_saves_whether_the_bridge_is_on() {
    let mut page = mobile(json!({}), &[], json!({}));
    let switch = "setting-row-mobileBridge.enabled";
    page.click(switch);
    assert!(!page.is_checked(switch));
    assert_eq!(did(&page), [saved_bridge(json!({ "enabled": false }))]);
    page.click(switch);
    assert_eq!(did(&page), [saved_bridge(json!({ "enabled": true }))]);
}

#[test]
fn the_hosted_relay_shows_its_address_and_its_mark() {
    let page = mobile(json!({}), &[], json!({}));
    assert!(page.is_checked("mobile-relay-mode-hosted"));
    assert_eq!(text(&page, "mobile-relay-mode-hosted"), "Kangentic");
    assert_eq!(value(&page), "wss://relay.kangentic.com");
    assert!(is_read_only(&page));
    assert!(!page.get(ADDRESS).is_disabled());
    assert!(page.find("mobile-relay-hosted-mark").is_some());
    let label = page.get(ADDRESS).attribute("aria-label").map(str::to_owned);
    assert_eq!(
        label.as_deref(),
        Some("Relay address, the Kangentic-operated relay")
    );
    assert!(!says(&page, "Official") && !says(&page, "Paired Devices"));
}

#[test]
fn the_local_and_the_own_relay_have_no_mark() {
    let mut page = mobile(json!({}), &[], json!({}));
    page.click("mobile-relay-mode-local");
    assert_eq!(did(&page), [saved_bridge(json!({ "relayMode": "local" }))]);
    assert_eq!(value(&page), "ws://127.0.0.1:8080");
    assert!(is_read_only(&page));
    assert!(page.find("mobile-relay-hosted-mark").is_none());
    page.click("mobile-relay-mode-custom");
    assert_eq!(did(&page), [saved_bridge(json!({ "relayMode": "custom" }))]);
    // Never the hosted address that stands in for an empty one.
    assert_eq!(value(&page), "");
    assert!(!is_read_only(&page));
    assert!(page.find("mobile-relay-hosted-mark").is_none());
    assert_eq!(
        page.get(ADDRESS).attribute("aria-label"),
        Some("Relay address")
    );
}

#[test]
fn only_a_development_build_offers_the_local_relay() {
    let state = json!({ "global": { "mobileBridge": { "enabled": true, "relayMode": "local" } } });
    let page = TabPage::open("mobile", state, answers(&[], json!({})));
    assert!(page.find("mobile-relay-mode-local").is_none());
    assert_eq!(value(&page), "wss://relay.kangentic.com");
}

#[test]
fn an_address_is_saved_once_when_its_field_is_left() {
    let mut page = mobile(
        json!({ "relayMode": "custom", "relayUrl": "" }),
        &[],
        json!({}),
    );
    page.type_in(ADDRESS, " wss://relay.mock.dev ");
    assert!(did(&page).is_empty());
    page.leave(ADDRESS);
    let address = json!({ "relayMode": "custom", "relayUrl": "wss://relay.mock.dev/" });
    assert_eq!(did(&page), [saved_bridge(address)]);
    assert_eq!(value(&page), "wss://relay.mock.dev/");
    page.type_in(ADDRESS, "  ");
    page.leave(ADDRESS);
    let emptied = json!({ "relayMode": "custom", "relayUrl": "" });
    assert_eq!(did(&page), [saved_bridge(emptied)]);
}

#[test]
fn an_address_that_is_no_good_is_not_saved() {
    let mut page = mobile(
        json!({ "relayMode": "custom", "relayUrl": "" }),
        &[],
        json!({}),
    );
    page.type_in(ADDRESS, "http://relay.mock.dev");
    page.leave(ADDRESS);
    assert!(text(&page, URL_ERROR).starts_with("Your phone will refuse to pair"));
    assert!(did(&page).is_empty());
    // Another relay takes the error away.
    page.click("mobile-relay-mode-hosted");
    assert!(page.find(URL_ERROR).is_none());
}

#[test]
fn leaving_the_address_of_the_hosted_relay_saves_nothing() {
    let mut page = mobile(json!({}), &[], json!({}));
    page.leave(ADDRESS);
    assert!(did(&page).is_empty());
    // Nor after an address of the user's own was typed before.
    page.click("mobile-relay-mode-custom");
    page.type_in(ADDRESS, "wss://relay.stale-draft.dev");
    page.leave(ADDRESS);
    page.click("mobile-relay-mode-hosted");
    did(&page);
    page.leave(ADDRESS);
    assert!(did(&page).is_empty());
}

#[test]
fn a_test_says_whether_the_relay_answers() {
    let reachable = json!({ "reachable": true, "version": "0.4.0", "latencyMs": 42 });
    let mut page = mobile(
        json!({}),
        &[],
        json!({ "mobile.testRelay": { "ok": reachable } }),
    );
    page.click(TEST);
    assert_eq!(
        did(&page),
        [json!(["mobile.testRelay", ["wss://relay.kangentic.com"]])]
    );
    let verdict = page.get(VERDICT);
    assert_eq!(verdict.text, "Reachable, 42 ms");
    assert_eq!(verdict.attribute("data-reachable"), Some("true"));
    assert_eq!(verdict.attribute("aria-description"), Some("Relay v0.4.0"));
    assert!(page.find(TEST_ERROR).is_none());

    answer(&page, &[], unreachable("ECONNREFUSED"));
    page.click(TEST);
    let verdict = page.get(VERDICT);
    assert_eq!(verdict.text, "No response");
    assert_eq!(verdict.attribute("data-reachable"), Some("false"));
    assert_eq!(verdict.attribute("aria-description"), Some("ECONNREFUSED"));
    assert_eq!(text(&page, TEST_ERROR), "ECONNREFUSED");
    // What another relay answered is not shown.
    page.click("mobile-relay-mode-custom");
    assert!(page.find(VERDICT).is_none() && page.find(TEST_ERROR).is_none());
}

#[test]
fn a_relay_that_says_nothing_about_itself_is_only_reachable() {
    let bare = json!({ "mobile.testRelay": { "ok": { "reachable": true, "version": null } } });
    let mut page = mobile(json!({}), &[], bare);
    page.click(TEST);
    let verdict = page.get(VERDICT);
    assert_eq!(verdict.text, "Reachable");
    assert_eq!(verdict.attribute("aria-description"), None);
}

#[test]
fn an_error_of_the_address_hides_the_one_of_the_test() {
    let mut page = mobile(
        json!({ "relayMode": "custom" }),
        &[],
        unreachable("NO ANSWER"),
    );
    page.type_in(ADDRESS, "http://not-a-websocket-url");
    page.leave(ADDRESS);
    page.click(TEST);
    assert_eq!(page.get(VERDICT).attribute("data-reachable"), Some("false"));
    assert!(page.find(URL_ERROR).is_some() && page.find(TEST_ERROR).is_none());
    page.type_in(ADDRESS, "wss://relay.example.com");
    page.leave(ADDRESS);
    page.click(TEST);
    assert_eq!(text(&page, TEST_ERROR), "NO ANSWER");
    assert!(page.find(URL_ERROR).is_none());
}

#[test]
fn an_answer_about_another_address_is_not_shown() {
    let own = json!({ "relayMode": "custom", "relayUrl": "wss://relay-one.mock.dev" });
    let mut page = mobile(own, &[], json!({}));
    page.click(TEST);
    assert!(page.get(TEST).is_disabled());
    page.type_in(ADDRESS, "wss://relay-two.mock.dev");
    let stale = json!({ "reachable": false, "reason": "STALE" });
    page.inside(|tabs| tabs.main.release("mobile.testRelay", stale));
    assert!(!page.get(TEST).is_disabled());
    assert!(page.find(VERDICT).is_none());
}

#[test]
fn there_is_nothing_to_test_without_an_address() {
    let page = mobile(
        json!({ "relayMode": "custom", "relayUrl": "" }),
        &[],
        json!({}),
    );
    assert!(page.get(TEST).is_disabled());
}

#[test]
fn pairing_goes_from_the_code_over_the_digits_to_the_phone() {
    let mut page = mobile(json!({}), &[], json!({}));
    page.click(START);
    assert_eq!(did(&page), [json!(["mobile.startPairing", []])]);
    let picture = page.get("alt=Pairing QR code");
    assert!(
        picture
            .attribute("src")
            .is_some_and(|src| src.starts_with("data:image"))
    );
    let digits = json!({ "digits": "123456", "phoneStaticPublicKeyHex": "deadbeef" });
    push(&mut page, "mobile.onPairingSas", digits);
    assert_eq!(text(&page, "mobile-pair-sas-digits"), "123456");
    assert!(page.find("mobile-pair-qr").is_none());

    // The phone confirms, and nobody has to say so here too.
    answer(&page, &[phone(PIXEL, "Pixel 9", json!({}))], json!({}));
    let confirmed = json!({ "deviceId": PIXEL, "displayName": "Pixel 9" });
    push(&mut page, "mobile.onPairingConfirmed", confirmed);
    push(&mut page, "mobile.onStateChanged", Value::Null);
    assert!(says(&page, "Paired: Pixel 9"));
    assert_eq!(text(&page, "mobile-device-name"), "Pixel 9");
    assert!(page.find("mobile-pair-waiting").is_none() && page.find(START).is_none());
}

#[test]
fn cancel_ends_a_pairing_with_the_code_or_the_digits() {
    let mut page = mobile(json!({}), &[], json!({}));
    page.click(START);
    did(&page);
    page.click("text:Cancel");
    assert_eq!(did(&page), [json!(["mobile.cancelPairing", []])]);
    assert!(page.find("mobile-pair-qr").is_none() && page.find(START).is_some());

    page.click(START);
    let digits = json!({ "digits": "654321", "phoneStaticPublicKeyHex": "facefeed" });
    push(&mut page, "mobile.onPairingSas", digits);
    page.click("text:Cancel");
    assert!(page.find("mobile-pair-waiting").is_none() && page.find(START).is_some());
}

#[test]
fn only_a_pairing_that_failed_says_why() {
    let mut page = mobile(json!({}), &[], json!({}));
    let mut end = |kind: &str| {
        page.click(START);
        let ended = json!({ "reason": "THE REASON", "kind": kind });
        push(&mut page, "mobile.onPairingEnded", ended);
        assert!(page.find("mobile-pair-qr").is_none() && page.find(START).is_some());
        says(&page, "THE REASON")
    };
    assert!(!end("cancelled"));
    assert!(end("failed"));
}

#[test]
fn a_pairing_that_cannot_start_says_why() {
    let refused = |error: &str| json!({ "mobile.startPairing": { "error": error } });
    let mut page = mobile(
        json!({}),
        &[],
        refused(
            "Error invoking remote method 'mobile:startPairing': RelayDialError: Relay connection closed before it opened",
        ),
    );
    page.click(START);
    assert!(says(&page, "Relay connection closed before it opened"));
    assert!(!says(&page, "Error invoking") && !says(&page, "RelayDialError"));
    assert!(page.find("mobile-pair-qr").is_none());
    answer(&page, &[], refused(""));
    page.click(START);
    assert!(says(&page, "Could not start pairing."));
    assert!(!says(&page, "Relay connection closed"));
}

#[test]
fn closing_the_tab_calls_the_pairing_off_and_forgets_how_the_last_one_went() {
    let mut page = mobile(json!({}), &[], json!({}));
    page.click(START);
    did(&page);
    let failed = json!({ "reason": "STALE", "kind": "failed" });
    push(&mut page, "mobile.onPairingEnded", failed);
    let confirmed = json!({ "deviceId": PIXEL, "displayName": "Pixel 9" });
    push(&mut page, "mobile.onPairingConfirmed", confirmed);
    page.close();
    assert_eq!(did(&page), [json!(["mobile.cancelPairing", []])]);
    let left = page.tabs().tabs.mobile.get();
    assert!(left.pairing_ended_reason.is_none() && left.pairing_confirmed.is_none());
    // Nobody listens any more.
    push(&mut page, "mobile.onStateChanged", Value::Null);
    assert!(page.asked().is_empty());
}

#[test]
fn nothing_can_be_paired_without_secure_storage() {
    let status = with(status(), json!({ "secureStorageAvailable": false }));
    let page = mobile(
        json!({}),
        &[],
        json!({ "mobile.getStatus": { "ok": status } }),
    );
    assert!(page.get(START).is_disabled());
    assert!(says(&page, "Secure storage is unavailable on this system"));
}

#[test]
fn a_row_shows_the_key_the_connection_and_the_day() {
    let since = json!({ "connectionStateSince": "2026-01-02T15:17:00.000Z" });
    let page = mobile(
        json!({}),
        &[phone(PIXEL, "Seeded iPhone", since)],
        json!({}),
    );
    assert_eq!(
        text(&page, "mobile-device-fingerprint"),
        "a1b2 c3d4 e5f6 0789"
    );
    assert_eq!(text(&page, "mobile-device-connection"), "Connected");
    let since = page.get("mobile-device-connection-since");
    // The hour is of the zone of this computer. It is another day than the one of `NOW`, so the day shows.
    assert!(since.text.starts_with("since 1/"), "{}", since.text);
    let whole = since.attribute("aria-description").unwrap_or_default();
    assert!(whole.contains("2026"), "{whole}");
    assert!(text(&page, "mobile-device-row").contains("Paired Jan 1, 2026"));
}

#[test]
fn each_state_of_a_connection_has_its_name_and_color() {
    let states = [
        ("connected", "Connected", "text-green-400"),
        ("connecting", "Connecting…", "text-amber-400"),
        ("reconnecting", "Reconnecting…", "text-amber-400"),
        ("closed", "Disconnected", "text-danger"),
        ("offline", "Offline", "text-fg-faint"),
    ];
    for (state, name, class) in states {
        let shown = phone(PIXEL, "Pixel 9", json!({ "connectionState": state }));
        let page = mobile(json!({}), &[shown], json!({}));
        assert_eq!(text(&page, "mobile-device-connection"), name);
        assert!(
            has_class(&page, "mobile-device-connection", class),
            "{state}"
        );
        assert!(page.find("mobile-device-connection-since").is_none());
    }
    let idle = phone(PIXEL, "Pixel 9", json!({ "connectionState": "idle" }));
    let page = mobile(json!({}), &[idle], json!({}));
    assert!(page.find("mobile-device-connection").is_none());
}

#[test]
fn a_phone_that_connects_later_says_so() {
    let steady = phone("steady", "Steady", json!({}));
    let joining = |state: &str| phone("joining", "Joining", json!({ "connectionState": state }));
    let mut page = mobile(
        json!({}),
        &[steady.clone(), joining("connecting")],
        json!({}),
    );
    assert_eq!(text(&page, "mobile-device-connection@1"), "Connecting…");
    answer(&page, &[steady, joining("connected")], json!({}));
    push(&mut page, "mobile.onStateChanged", Value::Null);
    assert_eq!(text(&page, "mobile-device-connection@0"), "Connected");
    assert_eq!(text(&page, "mobile-device-connection@1"), "Connected");
}

#[test]
fn the_pencil_renames_a_phone() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-edit");
    assert!(page.is_checked("edit-phone-access-full"));
    page.type_in("edit-phone-name", " Renamed ");
    answer(&page, &[phone(PIXEL, "Renamed", json!({}))], json!({}));
    page.click("edit-phone-save");
    // The permissions are as they were, so nobody asks for them.
    assert_eq!(
        did(&page),
        [json!(["mobile.renameDevice", [PIXEL, "Renamed"]])]
    );
    assert!(page.find("edit-phone-dialog").is_none());
    assert_eq!(text(&page, "mobile-device-name"), "Renamed");
}

#[test]
fn enter_in_the_name_saves() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-edit");
    page.type_in("edit-phone-name", "Entered");
    page.press("edit-phone-name", "Enter");
    assert_eq!(
        did(&page),
        [json!(["mobile.renameDevice", [PIXEL, "Entered"]])]
    );
    assert!(page.find("edit-phone-dialog").is_none());
}

#[test]
fn a_name_of_spaces_renames_nothing() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-edit");
    page.type_in("edit-phone-name", "   ");
    page.click("edit-phone-save");
    assert!(did(&page).is_empty());
    assert!(page.find("edit-phone-dialog").is_none());
}

#[test]
fn a_level_applies_at_once_and_the_one_it_has_does_nothing() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-access-full");
    assert!(did(&page).is_empty());
    let viewer = json!({ "capabilities": VIEW, "accessLevel": "view" });
    answer(&page, &[phone(PIXEL, "Pixel 9", viewer)], json!({}));
    page.click("mobile-device-access-view");
    assert_eq!(
        did(&page),
        [json!(["mobile.setDeviceCapabilities", [PIXEL, VIEW]])]
    );
    let level = |page: &TabPage| {
        let row = page.get("mobile-device-row");
        row.attribute("data-access-level").map(str::to_owned)
    };
    assert_eq!(level(&page).as_deref(), Some("view"));
    assert!(page.find("mobile-device-permission-count").is_none());
    page.click("mobile-device-access-full");
    assert_eq!(
        did(&page),
        [json!(["mobile.setDeviceCapabilities", [PIXEL, FULL]])]
    );
}

#[test]
fn a_refused_level_says_so_and_stays() {
    let refused = json!({ "mobile.setDeviceCapabilities": { "error": "stub rejection" } });
    let mut page = with_phone(refused);
    page.click("mobile-device-access-view");
    assert_eq!(
        page.toasts(),
        [json!([
            "error",
            "Couldn't change permissions",
            "Stub rejection."
        ])]
    );
    assert!(page.is_checked("mobile-device-access-full"));
}

#[test]
fn a_change_refused_after_the_tab_closed_says_so() {
    for (question, title) in [
        (
            "mobile.setDeviceCapabilities",
            "Couldn't change permissions",
        ),
        ("mobile.renameDevice", "Couldn't save phone"),
    ] {
        let mut page = with_phone(json!({}));
        page.inside(|tabs| tabs.main.answers.borrow_mut().remove(question));
        if question == "mobile.renameDevice" {
            page.click("mobile-device-edit");
            page.type_in("edit-phone-name", "Renamed");
            page.click("edit-phone-save");
        } else {
            page.click("mobile-device-access-view");
        }
        page.close();
        page.inside(|tabs| tabs.main.refuse(question, "stub rejection"));
        assert_eq!(page.toasts(), [json!(["error", title, "Stub rejection."])]);
    }
}

#[test]
fn a_refused_save_says_so_and_keeps_the_dialog() {
    let mut page = with_phone(json!({ "mobile.renameDevice": { "error": "stub rejection" } }));
    page.click("mobile-device-edit");
    page.type_in("edit-phone-name", "Renamed");
    page.click("edit-phone-save");
    assert_eq!(
        page.toasts(),
        [json!(["error", "Couldn't save phone", "Stub rejection."])]
    );
    assert!(!page.get("edit-phone-save").is_disabled());
    page.click("edit-phone-cancel");
    assert!(page.find("edit-phone-dialog").is_none());
}

#[test]
fn custom_opens_the_dialog_with_custom_lit() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-access-custom");
    assert!(page.is_checked("edit-phone-access-custom"));
    assert_eq!(text(&page, "edit-phone-count-view"), "5/5");
    assert_eq!(text(&page, "edit-phone-count-control"), "9/9");
    page.click("edit-phone-cancel");
    assert!(did(&page).is_empty());
    assert!(page.is_checked("mobile-device-access-full"));
}

#[test]
fn the_switches_make_a_level_or_custom() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-access-custom");
    page.click("edit-phone-section-toggle-control");
    assert_eq!(text(&page, "edit-phone-count-control"), "0/9");
    assert!(!page.is_checked("edit-phone-permission-send-user-message"));
    assert!(page.is_checked("edit-phone-access-view"));
    assert!(page.is_checked("edit-phone-section-toggle-view"));

    page.click("edit-phone-permission-read-diff");
    assert_eq!(text(&page, "edit-phone-count-view"), "4/5");
    assert!(!page.is_checked("edit-phone-section-toggle-view"));
    assert!(page.is_checked("edit-phone-access-custom"));

    // A level of the dialog sets its switches.
    page.click("edit-phone-access-full");
    assert_eq!(text(&page, "edit-phone-count-control"), "9/9");
    page.click("edit-phone-section-toggle-control");
    page.click("edit-phone-permission-read-diff");

    let kept = [
        "read-stream",
        "read-board",
        "board-tool-read",
        "register-push",
    ];
    let custom = json!({ "capabilities": kept, "accessLevel": "custom" });
    answer(&page, &[phone(PIXEL, "Pixel 9", custom)], json!({}));
    page.click("edit-phone-save");
    assert_eq!(
        did(&page),
        [json!(["mobile.setDeviceCapabilities", [PIXEL, kept]])]
    );
    assert_eq!(text(&page, "mobile-device-permission-count"), "4/14");
    // Custom on a phone that has it opens the dialog again.
    page.click("mobile-device-access-custom");
    assert_eq!(text(&page, "edit-phone-count-view"), "4/5");
}

#[test]
fn a_lower_level_in_the_dialog_takes_the_permissions_of_the_higher_one() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-edit");
    page.click("edit-phone-access-view");
    assert_eq!(text(&page, "edit-phone-count-control"), "0/9");
    assert!(!page.is_checked("edit-phone-permission-interactive-terminal"));
    page.click("edit-phone-save");
    assert_eq!(
        did(&page),
        [json!(["mobile.setDeviceCapabilities", [PIXEL, VIEW]])]
    );
}

#[test]
fn a_second_press_of_save_writes_nothing_more() {
    let mut page = with_phone(json!({}));
    page.inside(|tabs| tabs.main.answers.borrow_mut().remove("mobile.renameDevice"));
    page.click("mobile-device-edit");
    page.type_in("edit-phone-name", "Renamed");
    page.click("edit-phone-save");
    assert!(page.get("edit-phone-save").is_disabled());
    page.press("edit-phone-name", "Enter");
    assert_eq!(
        did(&page),
        [json!(["mobile.renameDevice", [PIXEL, "Renamed"]])]
    );
}

#[test]
fn the_dialog_goes_with_its_phone_and_does_not_come_back() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-edit");
    for phones in [vec![], vec![phone(PIXEL, "Pixel 9", json!({}))]] {
        answer(&page, &phones, json!({}));
        push(&mut page, "mobile.onStateChanged", Value::Null);
        assert!(page.find("edit-phone-dialog").is_none());
    }
    assert!(page.find("mobile-device-row").is_some());
}

#[test]
fn only_a_phone_of_the_rig_has_the_dev_badge() {
    let rig = phone("aaaa", "Dev phone", json!({ "addedByDevRig": true }));
    let page = mobile(
        json!({}),
        &[phone(PIXEL, "Pixel 9", json!({})), rig],
        json!({}),
    );
    assert_eq!(text(&page, "mobile-device-dev-badge"), "Dev");
    assert!(page.find("mobile-device-dev-badge@1").is_none());
    assert!(!text(&page, "mobile-device-row").contains("Dev"));
}

#[test]
fn a_phone_is_revoked_after_a_question() {
    let mut page = with_phone(json!({}));
    page.click("mobile-device-revoke");
    let question = "Revoke \"Pixel 9\" (a1b2 c3d4 e5f6 0789)? It loses access immediately";
    assert!(says(&page, question));
    page.click("text:Cancel");
    assert!(!says(&page, question) && did(&page).is_empty());
    page.click("mobile-device-revoke");
    answer(&page, &[], json!({}));
    page.click("text:Revoke");
    assert_eq!(did(&page), [json!(["mobile.revokeDevice", [PIXEL]])]);
    assert!(!says(&page, question));
    assert!(says(&page, "No devices paired yet."));
}

#[test]
fn the_phone_that_was_named_is_revoked_when_the_list_changes_its_order() {
    let phones = [
        phone(PIXEL, "Pixel 9", json!({})),
        phone("ffee", "Old phone", json!({})),
    ];
    let mut page = mobile(json!({}), &phones, json!({}));
    page.click("mobile-device-revoke@1");
    assert!(says(&page, "Revoke \"Old phone\""));
    let [first, second] = phones;
    answer(&page, &[second, first], json!({}));
    push(&mut page, "mobile.onStateChanged", Value::Null);
    page.click("text:Revoke");
    assert_eq!(did(&page), [json!(["mobile.revokeDevice", ["ffee"]])]);
}

#[test]
fn a_pairing_that_cannot_be_called_off_keeps_its_code() {
    let mut page = mobile(
        json!({}),
        &[],
        json!({ "mobile.cancelPairing": { "error": "stub rejection" } }),
    );
    page.click(START);
    page.click("text:Cancel");
    assert!(page.find("mobile-pair-qr").is_some());
}

#[test]
fn a_permission_this_version_does_not_know_is_counted_and_dropped_by_a_save() {
    let mut verbs: Vec<&str> = VIEW.to_vec();
    verbs.push("fly");
    let newer = json!({ "capabilities": verbs, "accessLevel": "custom" });
    let mut page = mobile(json!({}), &[phone(PIXEL, "Pixel 9", newer)], json!({}));
    assert_eq!(text(&page, "mobile-device-permission-count"), "6/14");
    page.click("mobile-device-edit");
    page.click("edit-phone-save");
    assert_eq!(
        did(&page),
        [json!(["mobile.setDeviceCapabilities", [PIXEL, VIEW]])]
    );
}

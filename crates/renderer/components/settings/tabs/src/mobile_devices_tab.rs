//! The bridge to the phones: its relay, the paired phones and pairing one: `MobileDevicesTab.tsx`.

pub mod edit_phone_dialog;
pub mod mobile_permission_labels;

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{Text, t};
use kangentic_protocol::roster::fingerprint::{FINGERPRINT_GROUPS, format_key_fingerprint};
use kangentic_shared_domain::js;
use kangentic_shared_domain::mobile_bridge::{
    resolve_relay_mode, resolve_relay_url, validate_relay_url,
};
use kangentic_shared_types::{
    AppConfig, AppConfigMobileBridge, AppConfigMobileBridgeRelayMode, MobileAccessLevel,
    MobileCapabilityVerb, MobileDeviceConnectionState, MobilePairedDevice,
    MobilePairingEndedPayloadKind, OrUnknown, RemoteServerStatus,
};
use kangentic_ui_common::asking::{Host, Show as _, ask, go_on, use_life};
use kangentic_ui_common::badges::pill::{Pill, PillSize, Trans};
use kangentic_ui_common::controls::external_link_button::ExternalLinkButton;
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::{self, Timeout};
use kangentic_ui_common::qr_image::QrImage;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::describe_ipc_error;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::icon::{
    CHECK, CIRCLE_EXCLAMATION_POINT, CODE, COPY, LOADER_CIRCLE, PENCIL, QR_CODE, SHIELD, SIGNAL,
    SMARTPHONE, TRASH_2, WIFI_OFF,
};
use kangentic_ui_kit::{Icon, use_core};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::setting_props;
use kangentic_ui_settings_panel::settings::setting_scope::{SettingScope, use_scoped_update};
use kangentic_ui_settings_panel::settings::settings_card::{CardTile, SettingsCard};
use kangentic_ui_stores::mobile::MobileState;
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_window_api::messages::mobile::{
    CancelPairing, OnPairingConfirmed, OnPairingEnded, OnPairingSas, OnStateChanged, TestRelay,
};
use serde_json::json;
use wasm_bindgen::JsCast as _;
use wasm_bindgen_futures::JsFuture;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::{change, choice, glyph, ids, saves, tile};
use crate::mobile_devices_tab::edit_phone_dialog::{
    EditPhoneDialog, PhoneAccessControl, capabilities_for_level,
};
use crate::toast::failure_toast;

const MOBILE_DOCS_URL: &str = "https://kangentic.com/mobile/";
const RELAY_DOCS_URL: &str = "https://kangentic.com/relay/";

const RELAY_SEARCH_IDS: [&str; 2] = ["mobileBridge.relayMode", "mobileBridge.relayUrl"];
const MOBILE_SEARCH_IDS: [&str; 3] = [
    "mobileBridge.pairing",
    "mobileBridge.devices",
    "mobileBridge.getApp",
];

const RELAY_ADDRESS_INPUT_BASE: &str = "bg-surface-hover border border-edge-input rounded py-1.5 pr-3 text-sm font-mono w-full focus:outline-none focus:border-accent";
const RELAY_VERDICT_CLASS: &str = "flex items-center gap-1.5 text-xs text-fg-secondary";

/// How long the name of a phone that was just paired shows.
const PAIRED_SHOWN_MS: i32 = 3000;
const COPIED_MS: i32 = 2000;

/// What a phone's connection is called, its class and its icon. Nothing for one that has none yet.
fn connection_state_display(
    state: &OrUnknown<MobileDeviceConnectionState>,
) -> Option<(String, &'static str, Element)> {
    use MobileDeviceConnectionState as State;
    let plain = |icon| {
        rsx! {
            Icon { icon, size: 12.0 }
        }
    };
    let turning = || {
        rsx! {
            Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin" }
        }
    };
    Some(match state.known()? {
        State::Connected => (t!("Connected"), "text-green-400", plain(CHECK)),
        State::Connecting => (t!("Connecting…"), "text-amber-400", turning()),
        State::Reconnecting => (t!("Reconnecting…"), "text-amber-400", turning()),
        State::Offline => (t!("Offline"), "text-fg-faint", plain(WIFI_OFF)),
        State::Closed => (
            t!("Disconnected"),
            "text-danger",
            plain(CIRCLE_EXCLAMATION_POINT),
        ),
        State::Idle => return None,
    })
}

#[component]
pub fn MobileDevicesTab(global_config: Shared<AppConfig>) -> Element {
    let update_global = use_scoped_update(SettingScope::Global);
    let bridge = global_config.mobile_bridge.clone();
    let enabled = bridge
        .as_ref()
        .and_then(|bridge| bridge.enabled)
        .unwrap_or(false);
    let mut card_ids = Vec::new();
    if !enabled {
        card_ids.extend(ids(RELAY_SEARCH_IDS));
        card_ids.extend(ids(MOBILE_SEARCH_IDS));
    }
    // Both live as long as the tab, as their state does in the original.
    let relay = use_relay(bridge.as_ref());
    let phones = use_phones();
    rsx! {
        div { class: "space-y-4",
            {tile!(SettingsCard, "mobileBridge.enabled", {
                icon: glyph(SMARTPHONE),
                search_ids: card_ids,
                checked: enabled,
                onchange: saves(update_global, "mobileBridge.enabled"),
                if !enabled {
                    CardTile { class: "flex flex-wrap items-center gap-2", test_id: "mobile-bridge-docs",
                        ExternalLinkButton {
                            label: t!("How the relay works"),
                            url: RELAY_DOCS_URL,
                            test_id: "mobile-relay-docs-link",
                        }
                        ExternalLinkButton {
                            label: t!("How to install and pair"),
                            url: MOBILE_DOCS_URL,
                            test_id: "mobile-get-app-docs-link",
                        }
                    }
                }
            })}
            if enabled {
                RelayCard { bridge, relay }
                PhonesCard { phones }
            }
            PhoneDialogs { phones }
        }
    }
}

/// What the tab keeps about the relay.
#[derive(Clone, PartialEq)]
struct Relay {
    draft: Signal<String>,
    draft_error: Signal<Option<Text>>,
    is_testing: Signal<bool>,
    result: Signal<Option<RemoteServerStatus>>,
    /// The number of the last test. A change of the address or of the relay takes one too, so that an answer
    /// about another address is not shown.
    request: Rc<Cell<u64>>,
}

impl Relay {
    fn next_request(&self) -> u64 {
        self.request.set(self.request.get() + 1);
        self.request.get()
    }

    fn forget_test(&self) {
        self.next_request();
        self.result.show(None);
        self.draft_error.show(None);
    }
}

fn use_relay(bridge: Option<&AppConfigMobileBridge>) -> Relay {
    let saved = bridge.and_then(|bridge| bridge.relay_url.clone());
    Relay {
        draft: use_signal(|| saved.unwrap_or_default()),
        draft_error: use_signal(|| None),
        is_testing: use_signal(|| false),
        result: use_signal(|| None),
        request: use_hook(Rc::default),
    }
}

#[component]
fn RelayCard(bridge: Option<AppConfigMobileBridge>, relay: Relay) -> Element {
    use AppConfigMobileBridgeRelayMode as Mode;
    let core = use_core();
    let is_dev = use_settings_tabs_app().is_dev;
    let update_global = use_scoped_update(SettingScope::Global);
    let mode = resolve_relay_mode(bridge.as_ref(), is_dev);
    let resolved_url = resolve_relay_url(bridge.as_ref(), is_dev);
    let heading = setting_props!("mobileBridge.relayMode");
    let is_custom = mode == Mode::Custom;
    let is_hosted = mode == Mode::Hosted;
    let draft = relay.draft;

    let option = |mode: Mode, label, tip| SegmentedControlOption {
        test_id: Some(format!("mobile-relay-mode-{}", mode.as_str())),
        ..choice(mode, label, tip)
    };
    let mut modes = Vec::new();
    if is_dev {
        modes.push(option(Mode::Local, t!("Local", context: "relay"), None));
    }
    modes.push(option(
        Mode::Hosted,
        "Kangentic".to_owned(),
        Some(t!("The Kangentic relay")),
    ));
    modes.push(option(
        Mode::Custom,
        t!("Custom", context: "relay"),
        Some(t!("A relay you run")),
    ));

    let test = {
        let (relay, resolved_url) = (relay.clone(), resolved_url.clone());
        move |_| {
            let relay_url = if is_custom {
                js::trim(&draft.peek()).to_owned()
            } else {
                resolved_url.clone()
            };
            let (core, relay, request) = (core.clone(), relay.clone(), relay.next_request());
            relay.is_testing.show(true);
            drop(go_on(async move {
                let answer = ask(&core, TestRelay { relay_url }).await;
                // Kept from the original: a test that fails, which main does not do by itself, says nothing.
                if let Ok(result) = answer
                    && relay.request.get() == request
                {
                    relay.result.show(Some(result));
                }
                relay.is_testing.show(false);
            }));
        }
    };
    let change_mode = {
        let relay = relay.clone();
        move |mode: OrUnknown<Mode>| {
            relay.forget_test();
            update_global.save(change("mobileBridge.relayMode", mode));
        }
    };
    let type_draft = {
        let relay = relay.clone();
        move |event: FormEvent| {
            relay.draft.show(event.value());
            relay.forget_test();
        }
    };
    let commit_draft = {
        let relay = relay.clone();
        move |_| {
            if !is_custom {
                return;
            }
            let typed = js::trim(&draft.peek()).to_owned();
            let save = |relay_url: &str| {
                let address = json!({ "relayMode": "custom", "relayUrl": relay_url });
                update_global.save(change("mobileBridge", address));
            };
            if typed.is_empty() {
                relay.draft_error.show(None);
                save("");
                return;
            }
            match validate_relay_url(&typed) {
                Ok(normalized) => {
                    relay.draft_error.show(None);
                    relay.draft.show(normalized.clone());
                    save(&normalized);
                }
                Err(reason) => relay.draft_error.show(Some(reason)),
            }
        }
    };

    let is_testing = (relay.is_testing)();
    let result = (relay.result)();
    let draft_error = (relay.draft_error)().map(|error| error.show());
    let is_draft_error = draft_error.is_some();
    let probe_reason = match &result {
        Some(RemoteServerStatus::NotReachable { reason, .. }) => Some(reason.clone()),
        _ => None,
    };
    let error_message = draft_error
        .or(probe_reason)
        .filter(|error| !error.is_empty());
    let input_space = if is_hosted { "pl-9" } else { "pl-3" };
    let input_look = if is_custom {
        "text-fg"
    } else {
        "text-fg-faint cursor-default"
    };
    rsx! {
        SettingsCard {
            icon: glyph(SIGNAL),
            label: heading.label,
            description: heading.description,
            search_ids: ids(RELAY_SEARCH_IDS),
            test_id: "mobile-relay-card",
            CardTile { class: "flex flex-col gap-3",
                div { class: "grid grid-cols-[1fr_auto] items-center gap-2",
                    SegmentedControl::<OrUnknown<Mode>> {
                        options: modes,
                        value: mode,
                        onchange: change_mode,
                        aria_label: t!("Relay"),
                        test_id: "mobile-relay-mode",
                        quiet: true,
                        full_width: true,
                    }
                    button {
                        r#type: "button",
                        onclick: test,
                        disabled: is_testing || (is_custom && js::trim(&draft.read()).is_empty()),
                        class: "justify-self-start flex items-center gap-1.5 px-3 py-1.5 text-sm rounded border border-edge-input bg-surface-hover text-fg-secondary hover:text-fg disabled:opacity-50 disabled:cursor-not-allowed",
                        "data-testid": "mobile-relay-test-connection",
                        if is_testing {
                            Icon { icon: LOADER_CIRCLE, size: 13.0, class: "animate-spin" }
                        } else {
                            Icon { icon: SIGNAL, size: 13.0 }
                        }
                        {t!("Test connection")}
                    }
                    div { class: "relative min-w-0",
                        if is_hosted {
                            Tooltip {
                                label: t!("Kangentic-operated relay"),
                                draw: move |tip: Vec<Attribute>| rsx! {
                                    span {
                                        aria_hidden: "true",
                                        class: "absolute left-3 top-1/2 -translate-y-1/2 text-accent-fg",
                                        "data-testid": "mobile-relay-hosted-mark",
                                        ..tip,
                                        Icon { icon: SHIELD, size: 14.0 }
                                    }
                                },
                            }
                        }
                        input {
                            r#type: "text",
                            class: "{RELAY_ADDRESS_INPUT_BASE} {input_space} {input_look}",
                            value: if is_custom { draft() } else { resolved_url },
                            placeholder: "wss://relay.example.com",
                            // As React writes it: Dioxus writes `readonly` as "true".
                            "readOnly": (!is_custom).then_some(""),
                            aria_label: if is_hosted {
                                t!("Relay address, the Kangentic-operated relay")
                            } else {
                                t!("Relay address")
                            },
                            "data-testid": "mobile-relay-url-input",
                            oninput: type_draft,
                            onblur: commit_draft,
                            onkeydown: move |event| {
                                if event.key() == Key::Enter
                                    && let Some(field) = page::focused()
                                    && let Ok(field) = field.dyn_into::<web_sys::HtmlElement>()
                                {
                                    // It has no way to fail that this field could do anything about.
                                    let _ = field.blur();
                                }
                            },
                        }
                    }
                    div { class: "h-6 flex items-center pl-3",
                        if let Some(result) = result {
                            RelayVerdict { result }
                        }
                    }
                    if let Some(message) = error_message {
                        p {
                            class: "col-span-2 text-xs text-danger",
                            "data-testid": if is_draft_error { "mobile-relay-url-error" } else { "mobile-relay-test-error" },
                            {message}
                        }
                    }
                }
                ExternalLinkButton {
                    label: t!("How the relay works"),
                    url: RELAY_DOCS_URL,
                    test_id: "mobile-relay-docs-link",
                }
            }
        }
    }
}

/// One `Tooltip` for both answers: a tip that is open stays open when the relay is tested again, as in the original.
#[component]
fn RelayVerdict(result: RemoteServerStatus) -> Element {
    let is_reachable = matches!(result, RemoteServerStatus::Reachable { .. });
    let (tip_text, verdict) = match result {
        RemoteServerStatus::Reachable {
            version,
            latency_ms,
            ..
        } => {
            let version = version.filter(|version| !version.is_empty());
            let version =
                version.map(|version| t!("Relay v{relayVersion}", relayVersion = version));
            let verdict = match latency_ms {
                None => t!("Reachable"),
                Some(latency) => t!(
                    "Reachable, {relayLatencyMs} ms",
                    relayLatencyMs = latency.get()
                ),
            };
            (version.unwrap_or_default(), verdict)
        }
        RemoteServerStatus::NotReachable { reason, .. } => (reason, t!("No response")),
    };
    rsx! {
        Tooltip {
            label: tip_text,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    class: RELAY_VERDICT_CLASS,
                    "data-testid": "mobile-relay-test-result",
                    "data-reachable": "{is_reachable}",
                    ..tip,
                    if is_reachable {
                        Icon { icon: CHECK, size: 13.0, class: "text-active shrink-0" }
                    } else {
                        Icon {
                            icon: CIRCLE_EXCLAMATION_POINT,
                            size: 13.0,
                            class: "text-attention shrink-0",
                        }
                    }
                    {verdict.clone()}
                }
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct EditTarget {
    device_id: String,
    opened_as_custom: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct RevokeTarget {
    device_id: String,
    display_name: String,
}

/// What the tab keeps about the phones.
#[derive(Clone, Copy, PartialEq)]
struct Phones {
    /// The code to scan, from the start of a pairing to its end.
    qr_uri: Signal<Option<String>>,
    link_copied: Signal<bool>,
    editing: Signal<Option<EditTarget>>,
    revoking: Signal<Option<RevokeTarget>>,
}

/// Loads the phones and hears about them until the tab is closed, which calls a pairing off.
fn use_phones() -> Phones {
    let core = use_core();
    let tabs = use_settings_tabs_app();
    let mobile = tabs.mobile.clone();
    let phones = Phones {
        qr_uri: use_signal(|| None),
        link_copied: use_signal(|| false),
        editing: use_signal(|| None),
        revoking: use_signal(|| None),
    };
    use_effect_on((), {
        let mobile = mobile.clone();
        move |()| {
            drop(mobile.load_status());
            drop(mobile.load_devices());
        }
    });
    use_effect_on((), {
        let mobile = mobile.clone();
        move |()| {
            let life = Life::default();
            let store = mobile.clone();
            tabs.hear(&life, move |OnPairingSas { payload }| {
                store.set(|state| state.set_pairing_sas(payload));
            });
            let store = mobile.clone();
            tabs.hear(&life, move |OnPairingConfirmed { payload }| {
                store.set(|state| state.set_pairing_confirmed(payload));
                phones.qr_uri.show(None);
            });
            let store = mobile.clone();
            tabs.hear(&life, move |OnPairingEnded { payload }| {
                if payload.kind == MobilePairingEndedPayloadKind::Failed {
                    store.set(|state| state.set_pairing_ended(payload.reason));
                }
                phones.qr_uri.show(None);
            });
            tabs.hear(&life, move |OnStateChanged {}| {
                drop(mobile.load_status());
                drop(mobile.load_devices());
            });
            life.end_on_drop()
        }
    });
    use_effect_on((), {
        let mobile = mobile.clone();
        move |()| {
            Subscription::new(move || {
                drop(go_on(async move { ask(&core, CancelPairing {}).await }));
                mobile.set(MobileState::clear_pairing_confirmed);
                mobile.set(MobileState::clear_pairing_ended);
            })
        }
    });
    let confirmed = use_store(mobile.store(), |state| state.pairing_confirmed.clone());
    use_effect_on(confirmed, move |confirmed| {
        confirmed.as_ref()?;
        Timeout::new(PAIRED_SHOWN_MS, move || {
            mobile.set(MobileState::clear_pairing_confirmed);
        })
    });
    use_effect_on((phones.link_copied)(), move |copied| {
        if !copied {
            return None;
        }
        Timeout::new(COPIED_MS, move || phones.link_copied.show(false))
    });
    phones
}

#[component]
fn PhonesCard(phones: Phones) -> Element {
    let mobile = use_settings_tabs_app().mobile.clone();
    let devices = use_store(mobile.store(), |state| state.devices.clone());
    let has_secure_storage = use_store(mobile.store(), |state| {
        let status = state.status.as_ref();
        status.map(|status| status.secure_storage_available)
    });
    rsx! {
        SettingsCard {
            icon: glyph(SMARTPHONE),
            label: t!("Phones"),
            description: t!("Phones paired to this desktop, identified by key fingerprint."),
            search_ids: ids(MOBILE_SEARCH_IDS),
            test_id: "mobile-phones-card",
            CardTile { class: "flex flex-col gap-2.5", test_id: "mobile-phones-tile",
                if has_secure_storage == Some(false) {
                    p { class: "text-xs text-danger",
                        {t!("Secure storage is unavailable on this system, so a device identity cannot be created.")}
                    }
                }
                if devices.is_empty() {
                    p { class: "text-sm text-fg-faint", {t!("No devices paired yet.")} }
                } else {
                    ul { class: "space-y-2",
                        for device in devices.iter() {
                            DeviceRow { key: "{device.device_id}", device: device.clone(), phones }
                        }
                    }
                }
                Pairing { phones, can_pair: has_secure_storage == Some(true) }
            }
            CardTile { class: "space-y-2", test_id: "mobile-get-app",
                p { class: "text-xs text-fg-muted",
                    {t!("Installing the app, pairing a phone, and push notifications.")}
                }
                ExternalLinkButton {
                    label: t!("How to install and pair"),
                    url: MOBILE_DOCS_URL,
                    test_id: "mobile-get-app-docs-link",
                }
            }
        }
    }
}

#[component]
fn DeviceRow(device: MobilePairedDevice, phones: Phones) -> Element {
    let app = use_stats_accounts_app();
    let mobile = use_settings_tabs_app().mobile.clone();
    let device = use_memo(use_reactive!(|device| device));
    let time = LocalTime::at(app.window.now() as f64);
    let pick_access_level = move |level: MobileAccessLevel| {
        let device = device.peek();
        if level == MobileAccessLevel::Custom {
            phones.editing.show(Some(EditTarget {
                device_id: device.device_id.clone(),
                opened_as_custom: true,
            }));
            return;
        }
        if device.access_level == level {
            return;
        }
        let toasts = app.toasts.clone();
        let changed =
            mobile.set_device_capabilities(&device.device_id, &capabilities_for_level(level));
        drop(go_on(async move {
            if let Err(error) = changed.await {
                toasts.add_toast(failure_toast(t!("Couldn't change permissions"), &error));
            }
        }));
    };
    let edit = move |_| {
        phones.editing.show(Some(EditTarget {
            device_id: device.peek().device_id.clone(),
            opened_as_custom: false,
        }));
    };
    let revoke = move |_| {
        let device = device.peek();
        phones.revoking.show(Some(RevokeTarget {
            device_id: device.device_id.clone(),
            display_name: device.display_name.clone(),
        }));
    };
    let device = device.read();
    let access_level = device.access_level.clone();
    let is_custom = access_level == MobileAccessLevel::Custom;
    let since = device.connection_state_since.clone();
    let since = since.filter(|since| !since.is_empty());
    let allowed_count = device.capabilities.len();
    let total_count = MobileCapabilityVerb::ALL.len();
    rsx! {
        li {
            class: "rounded-md bg-surface-hover/40 px-3 py-2 space-y-1.5",
            "data-testid": "mobile-device-row",
            "data-access-level": access_level.as_str(),
            div { class: "flex items-center justify-between gap-3",
                div { class: "min-w-0 flex items-center gap-2",
                    span {
                        class: "text-sm text-fg-secondary truncate",
                        "data-testid": "mobile-device-name",
                        {device.display_name.clone()}
                    }
                    Pill {
                        size: PillSize::Sm,
                        class: "shrink-0 bg-surface-hover/60 text-fg-faint font-mono",
                        "data-testid": "mobile-device-fingerprint",
                        {format_key_fingerprint(&device.device_id, FINGERPRINT_GROUPS)}
                    }
                    if device.added_by_dev_rig {
                        Tooltip {
                            label: t!("Added by the mobile dev rig from a dev build."),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                Pill {
                                    size: PillSize::Sm,
                                    class: "shrink-0 bg-warning/15 text-warning",
                                    "data-testid": "mobile-device-dev-badge",
                                    attributes: tip,
                                    Icon { icon: CODE, size: 12.0 }
                                    Trans { {t!("Dev")} }
                                }
                            },
                        }
                    }
                }
                div { class: "shrink-0 flex items-center gap-1",
                    Tooltip {
                        label: t!("Edit name and permissions"),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                class: "rounded p-1.5 text-fg-faint hover:text-fg hover:bg-surface-hover transition-colors",
                                "aria-label": t!("Edit phone"),
                                "data-testid": "mobile-device-edit",
                                onclick: edit,
                                ..tip,
                                Icon { icon: PENCIL, size: 14.0 }
                            }
                        },
                    }
                    Tooltip {
                        label: t!("Revoke"),
                        describe: false,
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                class: "rounded p-1.5 text-fg-faint hover:text-danger hover:bg-danger/10 transition-colors",
                                "aria-label": t!("Revoke"),
                                "data-testid": "mobile-device-revoke",
                                onclick: revoke,
                                ..tip,
                                Icon { icon: TRASH_2, size: 14.0 }
                            }
                        },
                    }
                }
            }
            div { class: "flex items-center gap-2 text-xs text-fg-faint",
                if let Some((label, class, icon)) = connection_state_display(&device.connection_state) {
                    span {
                        class: "flex items-center gap-1 {class}",
                        "data-testid": "mobile-device-connection",
                        {icon}
                        {label}
                    }
                    if let Some(since) = since {
                        Tooltip {
                            label: time.format_date_time(&*since),
                            draw: {
                                let since_time = time.format_short_date_time(&*since);
                                move |tip: Vec<Attribute>| rsx! {
                                    span { "data-testid": "mobile-device-connection-since", ..tip,
                                        {t!("since {sinceTime}", sinceTime = &since_time)}
                                    }
                                }
                            },
                        }
                    }
                    span { aria_hidden: "true", "|" }
                }
                span {
                    {t!("Paired {pairedDate}", pairedDate = time.format_date(&*device.paired_at))}
                }
            }
            div { class: "flex items-center justify-between gap-3 pt-0.5",
                div { class: "flex items-center gap-2",
                    span { class: "text-xs text-fg-muted", {t!("Permissions")} }
                    if is_custom {
                        Tooltip {
                            label: t!(
                                "{allowedCount} of {totalCount} permissions allowed", allowedCount =
                                allowed_count.to_string(), totalCount = total_count.to_string()
                            ),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                Pill {
                                    size: PillSize::Sm,
                                    class: "bg-surface-hover/60 text-fg-faint tabular-nums",
                                    "data-testid": "mobile-device-permission-count",
                                    attributes: tip,
                                    "{allowed_count}"
                                    {"/"}
                                    "{total_count}"
                                }
                            },
                        }
                    }
                }
                PhoneAccessControl {
                    value: access_level.clone(),
                    onchange: pick_access_level,
                    test_id: "mobile-device-access",
                }
            }
        }
    }
}

/// Pairing one more phone, from its button to the name of the phone.
#[component]
fn Pairing(phones: Phones, can_pair: bool) -> Element {
    let mobile = use_settings_tabs_app().mobile.clone();
    let loading = use_store(mobile.store(), |state| state.loading);
    let sas = use_store(mobile.store(), |state| state.pairing_sas.clone());
    let confirmed = use_store(mobile.store(), |state| state.pairing_confirmed.clone());
    let ended_reason = use_store(mobile.store(), |state| state.pairing_ended_reason.clone());
    let link_copied = (phones.link_copied)();
    let qr_uri = (phones.qr_uri)().filter(|uri| !uri.is_empty());

    let start = {
        let mobile = mobile.clone();
        move |_| {
            mobile.set(MobileState::clear_pairing_ended);
            mobile.set(MobileState::clear_pairing_confirmed);
            phones.link_copied.show(false);
            let mobile = mobile.clone();
            drop(go_on(async move {
                match mobile.start_pairing().await {
                    Ok(pairing) => phones.qr_uri.show(Some(pairing.qr_uri)),
                    Err(error) => {
                        let reason =
                            describe_ipc_error(&error, Some(&t!("Could not start pairing.")));
                        mobile.set(|state| state.set_pairing_ended(reason));
                    }
                }
            }));
        }
    };
    let cancel = use_callback(move |()| {
        let cancelled = mobile.cancel_pairing();
        drop(go_on(async move {
            if cancelled.await.is_ok() {
                phones.qr_uri.show(None);
            }
        }));
    });
    let copy = {
        let qr_uri = qr_uri.clone();
        move |_| {
            let Some((window, uri)) = page::window().zip(qr_uri.as_ref()) else {
                return;
            };
            let written = window.navigator().clipboard().write_text(uri);
            spawn(async move {
                if JsFuture::from(written).await.is_ok() {
                    phones.link_copied.show(true);
                }
            });
        }
    };
    if let Some(confirmed) = confirmed {
        return rsx! {
            div { class: "rounded-md border border-edge bg-surface-hover/40 p-4 flex items-center gap-2 text-sm text-fg",
                Icon { icon: CHECK, size: 16.0, class: "text-green-400" }
                {t!("Paired: {confirmedDeviceName}", confirmedDeviceName = &confirmed.display_name)}
            }
        };
    }
    let Some(qr_uri) = qr_uri else {
        return rsx! {
            div { class: "space-y-2",
                button {
                    r#type: "button",
                    class: "inline-flex items-center gap-1.5 rounded-md border border-edge bg-surface-hover px-3 py-1.5 text-sm text-fg hover:bg-surface-hover/70 transition-colors disabled:opacity-50",
                    onclick: start,
                    disabled: loading || !can_pair,
                    "data-testid": "mobile-pair-start",
                    Icon { icon: QR_CODE, size: 16.0 }
                    {t!("Pair a device")}
                }
                if let Some(reason) = ended_reason.filter(|reason| !reason.is_empty()) {
                    p { class: "text-xs text-danger", {reason} }
                }
            }
        };
    };
    if let Some(sas) = sas {
        return rsx! {
            div {
                class: "space-y-3 rounded-md border border-edge bg-surface-hover/40 p-4",
                "data-testid": "mobile-pair-waiting",
                p { class: "text-sm text-fg-secondary", {t!("Waiting for your phone…")} }
                span {
                    class: "text-lg font-mono tracking-widest text-fg",
                    "data-testid": "mobile-pair-sas-digits",
                    {sas.digits.clone()}
                }
                p { class: "text-xs text-fg-faint",
                    {t!("Your phone shows this code too. Confirm there to finish pairing.")}
                }
                button {
                    r#type: "button",
                    class: "rounded-md border border-edge px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover transition-colors",
                    onclick: move |_| cancel.call(()),
                    {t!("Cancel")}
                }
            }
        };
    }
    rsx! {
        div {
            class: "space-y-3 rounded-md border border-edge bg-surface-hover/40 p-4",
            "data-testid": "mobile-pair-qr",
            p { class: "text-sm text-fg-secondary",
                {t!("Scan this code with the Kangentic app on your phone.")}
            }
            QrImage { value: qr_uri, alt: t!("Pairing QR code") }
            div { class: "flex gap-2",
                button {
                    r#type: "button",
                    class: "inline-flex items-center gap-1.5 rounded-md border border-edge px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover transition-colors",
                    onclick: copy,
                    if link_copied {
                        Icon { icon: CHECK, size: 14.0 }
                    } else {
                        Icon { icon: COPY, size: 14.0 }
                    }
                    if link_copied {
                        {t!("Copied")}
                    } else {
                        {t!("Copy pairing link")}
                    }
                }
                button {
                    r#type: "button",
                    class: "rounded-md border border-edge px-3 py-1.5 text-sm text-fg-secondary hover:bg-surface-hover transition-colors",
                    onclick: move |_| cancel.call(()),
                    {t!("Cancel")}
                }
            }
            p { class: "text-xs text-fg-faint",
                {t!("No camera? Copy the link and paste it into the app.")}
            }
        }
    }
}

/// The dialogs over the tab. The original draws them with the bridge off too.
#[component]
fn PhoneDialogs(phones: Phones) -> Element {
    let mobile = use_settings_tabs_app().mobile.clone();
    let life = use_life();
    use_context_provider(|| Host(life));
    let devices = use_store(mobile.store(), |state| state.devices.clone());
    let target = (phones.editing)();
    let edited = target.as_ref().and_then(|target| {
        let mut devices = devices.iter();
        devices.find(|device| device.device_id == target.device_id)
    });
    // The dialog of a phone that is gone does not come back with it.
    let is_gone = target.is_some() && edited.is_none();
    use_effect_on(is_gone, move |is_gone| {
        if *is_gone {
            phones.editing.show(None);
        }
    });
    let close_edit = use_callback(move |()| phones.editing.show(None));
    let edited = edited.zip(target.as_ref());
    let edited =
        edited.map(|(device, target)| (Shared::new(device.clone()), target.opened_as_custom));
    let revoking = (phones.revoking)();
    rsx! {
        for (device, opened_as_custom) in edited {
            EditPhoneDialog {
                key: "{device.device_id}",
                device,
                opened_as_custom,
                onclose: close_edit,
            }
        }
        if let Some(target) = revoking {
            ConfirmDialog {
                title: t!("Revoke device"),
                message: t!(
                    "Revoke \"{revokeTargetName}\" ({revokeTargetFingerprint})? It loses access immediately and must be paired again to reconnect.",
                    revokeTargetName = &target.display_name, revokeTargetFingerprint =
                    format_key_fingerprint(&target.device_id, FINGERPRINT_GROUPS)
                ),
                confirm_label: t!("Revoke"),
                variant: ConfirmVariant::Danger,
                onconfirm: move |_| {
                    phones.revoking.show(None);
                    drop(mobile.revoke_device(&target.device_id));
                },
                oncancel: move |()| phones.revoking.show(None),
            }
        }
    }
}

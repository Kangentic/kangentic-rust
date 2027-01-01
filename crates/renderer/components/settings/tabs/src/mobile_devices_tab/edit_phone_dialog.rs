//! The name and the permissions of a paired phone: `EditPhoneDialog.tsx`.

use std::collections::BTreeSet;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_protocol::capabilities::levels::{self, MOBILE_CONTROL_VERBS, MOBILE_VIEW_VERBS};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::roster::fingerprint::{FINGERPRINT_GROUPS, format_key_fingerprint};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    MAX_DEVICE_NAME_LENGTH, MobileAccessLevel, MobileCapabilityVerb, MobilePairedDevice, OrUnknown,
};
use kangentic_ui_common::asking::{Host, Show as _, go_on};
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::dialogs::base_dialog::{
    BaseDialog, DialogFooterActions, DialogSaveAction,
};
use kangentic_ui_common::overlays::portal::Portal;
use kangentic_ui_common::page;
use kangentic_ui_kit::icon::{EYE, MOUSE_POINTER_CLICK, SHIELD};
use kangentic_ui_kit::{Icon, IconData};
use kangentic_ui_settings_panel::app::use_stats_accounts_app;
use kangentic_ui_settings_panel::settings::shared::{INPUT_CLASS, ToggleSwitch};
use kangentic_ui_stores::Shared;

use crate::app::use_settings_tabs_app;
use crate::fields::tile::choice;
use crate::mobile_devices_tab::mobile_permission_labels::{
    MobilePermissionGroup, mobile_access_level_options, mobile_permission_label,
};
use crate::toast::failure_toast;

/// The verbs a level grants, in the shared types. None for Custom, which has no fixed set.
pub(crate) fn capabilities_for_level(level: MobileAccessLevel) -> Vec<MobileCapabilityVerb> {
    let level = levels::MobileAccessLevel::from_wire(level.as_str());
    let verbs = level.and_then(levels::capabilities_for_level);
    in_shared_types(verbs.unwrap_or_default())
}

fn in_shared_types(verbs: &[CapabilityVerb]) -> Vec<MobileCapabilityVerb> {
    let named =
        |verb: &MobileCapabilityVerb| verbs.iter().any(|known| known.as_str() == verb.as_str());
    let mut shared: Vec<_> = MobileCapabilityVerb::ALL
        .iter()
        .copied()
        .filter(named)
        .collect();
    // In the order of the list, which is not the one of the type.
    shared.sort_by_key(|verb| {
        verbs
            .iter()
            .position(|known| known.as_str() == verb.as_str())
    });
    shared
}

/// What a phone may do, by name. A phone a newer version paired can hold a name this one does not know.
type Grant = BTreeSet<String>;

fn grant_of(verbs: &[MobileCapabilityVerb]) -> Grant {
    verbs.iter().map(|verb| verb.as_str().to_owned()).collect()
}

fn level_of(grant: &Grant) -> OrUnknown<MobileAccessLevel> {
    let names: Vec<&str> = grant.iter().map(String::as_str).collect();
    match levels::level_for_capabilities(&names) {
        levels::MobileAccessLevel::Full => MobileAccessLevel::Full,
        levels::MobileAccessLevel::View => MobileAccessLevel::View,
        levels::MobileAccessLevel::Custom => MobileAccessLevel::Custom,
    }
    .into()
}

#[component]
pub fn PhoneAccessControl(
    value: OrUnknown<MobileAccessLevel>,
    onchange: EventHandler<MobileAccessLevel>,
    #[props(into)] test_id: String,
) -> Element {
    let options = mobile_access_level_options().map(|option| SegmentedControlOption {
        test_id: Some(format!("{test_id}-{}", option.level.as_str())),
        ..choice(option.level, option.label.show(), Some(option.tip.show()))
    });
    rsx! {
        SegmentedControl::<OrUnknown<MobileAccessLevel>> {
            options: options.to_vec(),
            value,
            onchange: move |level: OrUnknown<MobileAccessLevel>| {
                if let Some(level) = level.known() {
                    onchange.call(level);
                }
            },
            quiet: true,
            test_id,
            aria_label: t!("Permissions"),
        }
    }
}

/// Provide the [`Host`] this was opened from. `onclose` has to come from its `use_callback`.
#[component]
pub fn EditPhoneDialog(
    device: Shared<MobilePairedDevice>,
    opened_as_custom: bool,
    onclose: EventHandler<()>,
) -> Element {
    let app = use_stats_accounts_app();
    let mobile = use_settings_tabs_app().mobile.clone();
    let Host(host) = use_context::<Host>();
    let mut name_draft = use_signal(|| device.display_name.clone());
    let mut grant_draft = use_signal(|| -> Grant {
        let names = device.capabilities.iter().map(OrUnknown::as_str);
        names.map(str::to_owned).collect()
    });
    let mut custom_pinned = use_signal(|| opened_as_custom);
    let saving = use_signal(|| false);
    let lit_level = if custom_pinned() {
        MobileAccessLevel::Custom.into()
    } else {
        level_of(&grant_draft.read())
    };
    let pick_level = use_callback(move |level| {
        custom_pinned.set(level == MobileAccessLevel::Custom);
        if level != MobileAccessLevel::Custom {
            grant_draft.set(grant_of(&capabilities_for_level(level)));
        }
    });
    let set_verbs = use_callback(
        move |(verbs, is_allowed): (Vec<MobileCapabilityVerb>, bool)| {
            custom_pinned.set(false);
            let verbs = grant_of(&verbs);
            let mut grant = grant_draft.write();
            if is_allowed {
                grant.extend(verbs);
            } else {
                grant.retain(|verb| !verbs.contains(verb));
            }
        },
    );
    let save = use_callback({
        let device = device.clone();
        move |()| {
            if *saving.peek() {
                return;
            }
            saving.show(true);
            let (app, mobile, host, device) =
                (app.clone(), mobile.clone(), host.clone(), device.clone());
            let name = js::trim(&name_draft.peek()).to_owned();
            let grant = grant_draft.peek().clone();
            drop(go_on(async move {
                let work = async {
                    if !name.is_empty() && name != device.display_name {
                        mobile.rename_device(&device.device_id, &name).await?;
                    }
                    let verbs = MobileCapabilityVerb::ALL.iter().copied();
                    let grant: Vec<_> =
                        verbs.filter(|verb| grant.contains(verb.as_str())).collect();
                    let names: Vec<_> = grant.iter().map(|verb| verb.as_str()).collect();
                    let held: Vec<_> = device.capabilities.iter().map(OrUnknown::as_str).collect();
                    if !levels::same_verb_set(&names, &held) {
                        mobile
                            .set_device_capabilities(&device.device_id, &grant)
                            .await?;
                    }
                    Ok(())
                };
                match work.await {
                    Ok(()) if host.is_over() => {}
                    Ok(()) => onclose.call(()),
                    Err(error) => {
                        app.toasts
                            .add_toast(failure_toast(t!("Couldn't save phone"), &error));
                        saving.show(false);
                    }
                }
            }));
        }
    });
    let fingerprint = format_key_fingerprint(&device.device_id, FINGERPRINT_GROUPS);
    rsx! {
        Portal {
            draw: move |portal: Vec<Attribute>| {
                let fingerprint = fingerprint.clone();
                rsx! {
                    div { "data-settings-layer": "true", ..portal,
                        BaseDialog {
                            onclose,
                            title: rsx! { {t!("Edit phone")} },
                            subtitle: rsx! {
                                span { class: "font-mono", {fingerprint} }
                            },
                            icon: rsx! {
                                Icon { icon: SHIELD, size: 16.0, class: "text-fg-muted" }
                            },
                            class: "w-[440px] max-w-[90vw] max-h-[90vh]",
                            body_class: "min-h-0 flex-1 overflow-y-auto flex flex-col gap-4",
                            z_index: "z-[60]",
                            test_id: "edit-phone-dialog",
                            save: DialogSaveAction { onsave: save, disabled: saving() },
                            footer: rsx! {
                                DialogFooterActions {
                                    oncancel: onclose,
                                    onconfirm: save,
                                    confirm_label: t!("Save"),
                                    confirm_disabled: saving(),
                                    cancel_test_id: "edit-phone-cancel",
                                    confirm_test_id: "edit-phone-save",
                                }
                            },
                            label { class: "flex flex-col gap-1.5",
                                span { class: "text-sm text-fg-secondary", {t!("Name")} }
                                input {
                                    onmounted: move |event| {
                                        if let Some(input) = page::mounted(&event) {
                                            page::focus(&input);
                                        }
                                    },
                                    r#type: "text",
                                    maxlength: MAX_DEVICE_NAME_LENGTH.to_string(),
                                    class: INPUT_CLASS,
                                    value: name_draft(),
                                    oninput: move |event| name_draft.set(event.value()),
                                    onkeydown: move |event| {
                                        if event.key() == Key::Enter {
                                            event.prevent_default();
                                            save.call(());
                                        }
                                    },
                                    "data-testid": "edit-phone-name",
                                }
                            }
                            div { class: "flex items-center justify-between gap-3",
                                span { class: "text-sm text-fg-secondary", {t!("Permissions")} }
                                PhoneAccessControl {
                                    value: lit_level.clone(),
                                    onchange: pick_level,
                                    test_id: "edit-phone-access",
                                }
                            }
                            PermissionSection {
                                group: MobilePermissionGroup::View,
                                icon: EYE,
                                verbs: in_shared_types(&MOBILE_VIEW_VERBS),
                                grant: grant_draft(),
                                onsetverbs: set_verbs,
                            }
                            PermissionSection {
                                group: MobilePermissionGroup::Control,
                                icon: MOUSE_POINTER_CLICK,
                                verbs: in_shared_types(&MOBILE_CONTROL_VERBS),
                                grant: grant_draft(),
                                onsetverbs: set_verbs,
                            }
                        }
                    }
                }
            },
        }
    }
}

#[component]
fn PermissionSection(
    group: MobilePermissionGroup,
    icon: IconData,
    verbs: Vec<MobileCapabilityVerb>,
    grant: Grant,
    onsetverbs: EventHandler<(Vec<MobileCapabilityVerb>, bool)>,
) -> Element {
    let (name, scope) = group.labels();
    let group_name = name.show();
    let group = group.as_str();
    let allowed_count = verbs
        .iter()
        .filter(|verb| grant.contains(verb.as_str()))
        .count();
    let total_count = verbs.len();
    let rows = verbs.clone().into_iter().map(|verb| {
        let label = mobile_permission_label(verb);
        let permission_name = label.name.show();
        let verb_name = verb.as_str();
        rsx! {
            li { key: "{verb_name}", class: "flex items-center gap-3 px-3 py-2",
                div { class: "min-w-0 flex-1",
                    p { class: "text-sm text-fg-secondary", {permission_name.clone()} }
                    p { class: "truncate text-xs text-fg-faint", {label.description.show()} }
                }
                ToggleSwitch {
                    checked: grant.contains(verb_name),
                    onchange: move |checked| onsetverbs.call((vec![verb], checked)),
                    aria_label: permission_name,
                    test_id: "edit-phone-permission-{verb_name}",
                }
            }
        }
    });
    rsx! {
        section {
            class: "rounded-md border border-edge",
            "data-testid": "edit-phone-section-{group}",
            div { class: "flex items-center gap-3 rounded-t-md bg-surface-hover/40 px-3 py-2",
                span { class: "flex shrink-0 text-fg-muted",
                    Icon { icon, size: 14.0 }
                }
                div { class: "min-w-0 flex-1",
                    div { class: "flex items-center gap-2",
                        span { class: "text-sm font-semibold text-fg", {group_name.clone()} }
                        Pill {
                            size: PillSize::Sm,
                            class: "bg-surface-hover/60 text-fg-faint tabular-nums",
                            "data-testid": "edit-phone-count-{group}",
                            "{allowed_count}"
                            {"/"}
                            "{total_count}"
                        }
                    }
                    p { class: "truncate text-xs text-fg-muted", {scope.show()} }
                }
                ToggleSwitch {
                    checked: allowed_count == total_count,
                    onchange: move |checked| onsetverbs.call((verbs.clone(), checked)),
                    aria_label: t!("All {groupName} permissions", groupName = group_name),
                    test_id: "edit-phone-section-toggle-{group}",
                }
            }
            ul { class: "divide-y divide-edge/60", {rows} }
        }
    }
}

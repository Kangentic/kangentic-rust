use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::remote::host_held_by_another_installation;
use kangentic_shared_types::SshHostConnectionState;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::i18n::host_status_copy::describe_host_link_detail;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_EXCLAMATION_POINT, LOADER_CIRCLE, SERVER};

use kangentic_ui_hooks::projects::sidebar_app::use_sidebar_app;

/// The host a project is on, and how the way to it is.
#[component]
pub fn HostChip(host_id: String) -> Element {
    let app = use_sidebar_app();
    let status = use_store(app.hosts.store(), move |ssh| {
        ssh.hosts
            .iter()
            .find(|status| status.host.id == host_id)
            .cloned()
    });
    let Some(status) = status else {
        return VNode::empty();
    };
    let state = status.state;
    let state_word = match state {
        SshHostConnectionState::Connected => t!("Connected"),
        SshHostConnectionState::Unreachable => t!("Unreachable"),
        SshHostConnectionState::Stopped => t!("Stopped"),
        SshHostConnectionState::Connecting => t!("Connecting…"),
        SshHostConnectionState::Reconnecting => t!("Reconnecting…"),
    };
    let detail = status.detail.as_deref();
    let held = host_held_by_another_installation(detail).then(|| describe_host_link_detail(detail));
    let label = t!(
        "{hostName}: {stateLabel}",
        hostName = &status.host.name,
        stateLabel = held.flatten().unwrap_or(state_word)
    );
    let tone = if state == SshHostConnectionState::Unreachable {
        "border-danger/50 text-danger"
    } else {
        "border-edge text-fg-faint"
    };
    rsx! {
        Tooltip {
            trigger_name: String::new(),
            label,
            draw: move |mut tip: Vec<Attribute>| {
                tip.push(Attribute::new("data-host-state", state.as_str(), None, false));
                tip.push(Attribute::new("data-testid", "project-host-chip", None, false));
                tip.sort_by_key(|attribute| attribute.name);
                rsx! {
                    IconSlot { size: 20.0, class: "shrink-0 rounded border {tone}", attributes: tip,
                        match state {
                            SshHostConnectionState::Unreachable => rsx! {
                                Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 12.0, "aria-hidden": "true" }
                            },
                            SshHostConnectionState::Connecting | SshHostConnectionState::Reconnecting => rsx! {
                                Icon { icon: LOADER_CIRCLE, size: 12.0, class: "animate-spin", "aria-hidden": "true" }
                            },
                            SshHostConnectionState::Connected | SshHostConnectionState::Stopped => rsx! {
                                Icon { icon: SERVER, size: 12.0, "aria-hidden": "true" }
                            },
                        }
                    }
                }
            },
        }
    }
}

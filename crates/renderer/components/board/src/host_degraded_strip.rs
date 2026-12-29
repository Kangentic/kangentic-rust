//! Says above the board that the project's SSH host cannot be reached.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::remote::host_held_by_another_installation;
use kangentic_shared_types::{Project, SshHostConnectionState};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::i18n::host_status_copy::describe_host_link_detail;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_EXCLAMATION_POINT, LOADER_CIRCLE, REFRESH_CW};
use kangentic_ui_stores_board::Shared;

use crate::board_page::use_board_page;
use crate::rich_text::without_tags;

#[component]
pub fn HostDegradedStrip(project: Shared<Project>) -> Element {
    let page = use_board_page();
    let hosts = use_store(page.ssh.store(), |state| state.hosts.clone());
    let mut is_reconnecting = use_signal(|| false);
    let remote = project.remote.as_ref().and_then(Option::as_ref);
    let host_id = remote
        .map(|remote| remote.host_id.as_str())
        .filter(|host_id| !host_id.is_empty());
    let status = host_id.and_then(|host_id| hosts.iter().find(|status| status.host.id == host_id));
    let Some(status) = status.filter(|status| status.state != SshHostConnectionState::Connected)
    else {
        return VNode::empty();
    };
    let host_name = status.host.name.as_str();
    let unreachable = status.state == SshHostConnectionState::Unreachable;
    let waiting = matches!(
        status.state,
        SshHostConnectionState::Connecting | SshHostConnectionState::Reconnecting
    );
    let detail = status.detail.as_deref();
    let held_detail = Some(detail)
        .filter(|detail| unreachable && host_held_by_another_installation(*detail))
        .and_then(describe_host_link_detail)
        .filter(|detail| !detail.is_empty());
    let text = held_detail.clone().unwrap_or_else(|| {
        let text = if unreachable {
            t!(
                "{hostName} is unreachable. Its agents keep running.",
                hostName = host_name
            )
        } else {
            t!(
                "Reconnecting to {hostName}. Its agents keep running.",
                hostName = host_name
            )
        };
        without_tags(&text)
    });
    let look = if unreachable {
        "border-danger/40 bg-danger/10 text-danger"
    } else {
        "border-edge bg-surface-hover/40 text-fg-muted"
    };
    let status_id = status.host.id.clone();
    let reconnect = move |_| {
        is_reconnecting.set(true);
        let answer = page.ssh.reconnect_host(&status_id);
        // The host's own state says whether it worked.
        spawn(async move {
            // The state of the host says it, and the core has reported it.
            let _ = answer.await;
            is_reconnecting.set(false);
        });
    };
    rsx! {
        div {
            role: "status",
            "data-testid": "host-degraded-strip",
            "data-host-state": status.state.as_str(),
            class: "flex items-center gap-2 border-b px-4 py-1.5 text-xs {look}",
            if waiting {
                Icon { icon: LOADER_CIRCLE, size: 13.0, class: "shrink-0 animate-spin" }
            } else {
                Icon { icon: CIRCLE_EXCLAMATION_POINT, size: 13.0, class: "shrink-0" }
            }
            Tooltip {
                label: held_detail.unwrap_or_default(),
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        class: "min-w-0 flex-1 truncate",
                        "data-testid": "host-degraded-text",
                        ..tip,
                        {text.clone()}
                    }
                },
            }
            if unreachable {
                button {
                    r#type: "button",
                    disabled: is_reconnecting(),
                    onclick: reconnect,
                    class: "inline-flex shrink-0 items-center gap-1.5 rounded border border-current/40 px-2 py-0.5 hover:bg-surface-hover/60 disabled:opacity-50",
                    "data-testid": "host-degraded-reconnect",
                    "aria-label": t!("Reconnect to {hostName}", hostName = host_name),
                    Icon { icon: REFRESH_CW, size: 12.0 }
                    {t!("Reconnect")}
                }
            }
        }
    }
}

//! `register-all.ts`: starts every part of the app in its order, and connects the messages of the window.
//!
//! - [`start_all`] is the order. The parts are made by whoever joins the app, and are a [`AppParts`] here.
//! - [`listeners`] hear what the sessions tell.
//! - [`answers`] are what the parts ask of the rest of the app.
//! - [`renderer_reports`] has the three messages the original answers in that file itself.

pub mod answers;
pub(super) mod called_off;
pub(super) mod detached;
pub mod ipc_context;
pub mod listeners;
pub mod message_failures;
pub mod messages;
pub mod nothing_yet;
pub mod renderer_reports;
pub mod send_to_renderer;

use kangentic_shared_domain::agent::agent_session_cap;
use kangentic_shared_domain::mobile_bridge::{KANGENTIC_HOSTED_RELAY_URL, resolve_relay_url};
use kangentic_shared_types::{AppConfig, Number};

/// One part of the app that starts, listens or is told something when the app registers.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// `ptyHostTransport.start()`. Before anything can start a terminal.
    TerminalHost,
    /// `new MobileBridgeService(..)`, switched off until [`Step::PhoneLink`].
    PhoneLinkMade {
        relay_url: String,
    },
    /// `mobileBridgeService.attachContext`. It needs what it calls before its first [`Step::PhoneLink`].
    PhoneLinkContext,
    DesktopNotifier,
    AppBadge,
    ActivityIntervals,
    /// `setBoardPriorityLevelLookup`
    PriorityLevels,
    TerminalNamer,
    TerminalLeftovers,
    TerminalHistory,
    /// The listeners of [`listeners::RemoteTerminalRows`].
    RemoteTerminalRows,
    /// `startPlanApprovalWriter`
    PlanApprovals,
    /// `sessionManager.setMaxConcurrent`, before anything can start an agent. `None` is no limit.
    SessionCap(Option<Number>),
    /// `registerAccountHandlers`, before anything can start an agent too.
    Accounts,
    /// `mobileBridgeService.reconcile`
    PhoneLink {
        is_enabled: bool,
        relay_url: String,
    },
    /// The listeners of [`listeners::HostLosses`]. They have to come after those of the history, which lets go of the
    /// conversation that they take.
    HostLosses,
    Projects,
    TaskCrud,
    TaskArchive,
    TaskMove,
    TaskBranch,
    TaskSettings,
    Sessions,
    TurnEndAutomations,
    HeldMessages,
    WorkflowHangCheck,
    WorkflowEngine,
    Workflows,
    LeftoverProcesses,
    LocalArtifacts,
    CommandTerminals,
    ShellPanes,
    CommandTerminalRestores,
    Transcription,
    Board,
    Backlog,
    GitDiff,
    GitActions,
    Browser,
    Search,
    Transcripts,
    UsageStats,
    System,
    PhoneSettings,
    SshHosts,
    Monitor,
    PausedTasks,
    McpServer,
    TaskDetails,
    /// `sessionManager.setTaskWindowLookup`, with [`answers::OpenTaskWindows`].
    TaskWindowLookup,
    PopOuts,
    /// `retrievalService.attach`
    SearchIndex,
    /// `startMetricsSnapshotTimer`
    MetricsSnapshots,
    /// `remoteHosting.connectAll()`, once everything above has had its turn. A host that is down never delays the
    /// window. Its answer goes through [`answers::connect_hosts`].
    ConnectHosts,
}

/// The parts of the app, made and not started.
pub trait AppParts {
    /// The settings of the app. No project is open yet.
    fn settings(&self) -> AppConfig;

    /// Starts one part. The next step comes when this returns.
    fn start(&self, step: Step);
}

/// The body of `registerAllIpc`: takes each step once, in the order that the original does. Who hears an event first
/// depends on it, and nothing may start an agent before the limits and the accounts are there.
///
/// `is_dev_build` is `__KANGENTIC_DEV__`: whether the app has the tools for developers. It is handed in, because a feature of
/// this crate would make Cargo build it, and all above it, once for a preview and once for the tests.
pub fn start_all(parts: &dyn AppParts, is_dev_build: bool) {
    let before = [
        Step::TerminalHost,
        Step::PhoneLinkMade {
            relay_url: KANGENTIC_HOSTED_RELAY_URL.to_owned(),
        },
        Step::PhoneLinkContext,
        Step::DesktopNotifier,
        Step::AppBadge,
        Step::ActivityIntervals,
        Step::PriorityLevels,
        Step::TerminalNamer,
        Step::TerminalLeftovers,
        Step::TerminalHistory,
        Step::RemoteTerminalRows,
        Step::PlanApprovals,
    ];
    before.into_iter().for_each(|step| parts.start(step));
    let settings = parts.settings();
    let phone_link = settings.mobile_bridge.as_ref();
    let after = [
        Step::SessionCap(agent_session_cap(Some(&settings.agent))),
        Step::Accounts,
        Step::PhoneLink {
            is_enabled: phone_link
                .and_then(|phone_link| phone_link.enabled)
                .unwrap_or(false),
            relay_url: resolve_relay_url(phone_link, is_dev_build),
        },
        Step::HostLosses,
        Step::Projects,
        Step::TaskCrud,
        Step::TaskArchive,
        Step::TaskMove,
        Step::TaskBranch,
        Step::TaskSettings,
        Step::Sessions,
        Step::TurnEndAutomations,
        Step::HeldMessages,
        Step::WorkflowHangCheck,
        Step::WorkflowEngine,
        Step::Workflows,
        Step::LeftoverProcesses,
        Step::LocalArtifacts,
        Step::CommandTerminals,
        Step::ShellPanes,
        Step::CommandTerminalRestores,
        Step::Transcription,
        Step::Board,
        Step::Backlog,
        Step::GitDiff,
        Step::GitActions,
        Step::Browser,
        Step::Search,
        Step::Transcripts,
        Step::UsageStats,
        Step::System,
        Step::PhoneSettings,
        Step::SshHosts,
        Step::Monitor,
        Step::PausedTasks,
        Step::McpServer,
        Step::TaskDetails,
        Step::TaskWindowLookup,
        Step::PopOuts,
        Step::SearchIndex,
        Step::MetricsSnapshots,
        Step::ConnectHosts,
    ];
    after.into_iter().for_each(|step| parts.start(step));
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use kangentic_shared_domain::mobile_bridge::LOCAL_DEV_RELAY_URL;
    use kangentic_shared_types::{AppConfigMobileBridge, AppConfigMobileBridgeRelayMode};

    use super::*;

    /// Writes down the relay that a start with the local one chosen gives the phones.
    #[derive(Default)]
    struct Relay(RefCell<String>);

    impl AppParts for Relay {
        fn settings(&self) -> AppConfig {
            AppConfig {
                mobile_bridge: Some(AppConfigMobileBridge {
                    relay_mode: Some(AppConfigMobileBridgeRelayMode::Local.into()),
                    ..AppConfigMobileBridge::default()
                }),
                ..AppConfig::default()
            }
        }

        fn start(&self, step: Step) {
            if let Step::PhoneLink { relay_url, .. } = step {
                self.0.replace(relay_url);
            }
        }
    }

    #[test]
    fn only_an_app_with_the_tools_for_developers_dials_the_local_relay() {
        for (is_dev_build, relay_url) in [
            (true, LOCAL_DEV_RELAY_URL),
            (false, KANGENTIC_HOSTED_RELAY_URL),
        ] {
            let parts = Relay::default();
            start_all(&parts, is_dev_build);
            assert_eq!(parts.0.into_inner(), relay_url);
        }
    }
}

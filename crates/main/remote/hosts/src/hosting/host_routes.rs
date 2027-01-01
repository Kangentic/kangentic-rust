//! `src/main/remote/host-routes.ts`: where each command and request of the pty host goes, once some
//! terminals run on another computer.

use kangentic_remote_link::link::link_hub::{CommandRoute, RequestRoute, Routes};

/// `COMMAND_ROUTES`. `None` for a command the original does not know.
#[must_use]
pub fn command_route(kind: &str) -> Option<CommandRoute> {
    Some(match kind {
        "write" | "enqueueWrite" | "sealUserInput" | "resizePty" | "kill" => CommandRoute::ByPty,
        "resizeBuffer"
        | "markResized"
        | "resetTerminalModes"
        | "closeHistoryView"
        | "setActivity"
        | "setAgentSessionIdKnown"
        | "finalizeTranscript"
        | "cancelSpawn"
        | "initSession" => CommandRoute::BySession,
        "removeSession" => CommandRoute::CoreAndSession,
        "setRendererFocus" | "forgetRenderer" | "setTapped" | "releaseBackpressure" => {
            CommandRoute::EveryHost
        }
        "cliSpawn" | "cliWrite" | "cliEndInput" | "cliStop" | "shutdown" => CommandRoute::Core,
        _ => return None,
    })
}

/// `REQUEST_ROUTES`. `None` for a request the original does not know.
#[must_use]
pub fn request_route(method: &str) -> Option<RequestRoute> {
    Some(match method {
        "spawn" => RequestRoute::Spawn,
        "getScrollback"
        | "getScrollbackForRenderer"
        | "getPromptDraft"
        | "getSerializedFrame"
        | "getSeedFrame"
        | "getRawScrollback"
        | "getOutputPeek"
        | "openHistoryView" => RequestRoute::BySession,
        "drainWrites" => RequestRoute::ByPty,
        "remote" => RequestRoute::Router,
        "getDiagnostics"
        | "ping"
        | "closeProject"
        | "exec"
        | "listProcesses"
        | "reapTaggedProcesses"
        | "stopReportedProcess"
        | "checkReportedProcesses"
        | "probeTaskProcesses"
        | "censusHostMemory"
        | "awaitAgentExit"
        | "spawnRaw"
        | "appNapSelfCheck"
        | "devArmRoundTripProbe"
        | "devReadRoundTripProbe"
        | "devLagReport"
        | "devCpuProfile" => RequestRoute::Core,
        _ => return None,
    })
}

/// Both tables, for the hub that sends by them.
pub const ROUTES: Routes = Routes {
    command: command_route,
    request: request_route,
};

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::*;
    use kangentic_port_fixtures::load;

    const fn command_name(route: CommandRoute) -> &'static str {
        match route {
            CommandRoute::Router => "router",
            CommandRoute::EveryHost => "every-host",
            CommandRoute::CoreAndSession => "core-and-session",
            CommandRoute::ByPty => "by-pty",
            CommandRoute::BySession => "by-session",
            CommandRoute::Core => "core",
        }
    }

    const fn request_name(route: RequestRoute) -> &'static str {
        match route {
            RequestRoute::Router => "router",
            RequestRoute::Spawn => "spawn",
            RequestRoute::ByPty => "by-pty",
            RequestRoute::BySession => "by-session",
            RequestRoute::Core => "core",
        }
    }

    /// The recording holds the whole tables, so a name the port lacks fails here.
    #[test]
    fn sends_everything_where_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "host-routes") {
            let (commands, requests): (Vec<String>, Vec<String>) =
                (case.argument(0), case.argument(1));
            let commands: IndexMap<_, _> = commands
                .iter()
                .map(|kind| (kind, command_route(kind).map(command_name)))
                .collect();
            let requests: IndexMap<_, _> = requests
                .iter()
                .map(|method| (method, request_route(method).map(request_name)))
                .collect();
            case.assert_returns(&(commands, requests));
        }
    }
}

#[cfg(test)]
mod unknown_names {
    use super::*;

    /// A name that no route has goes nowhere, as a look in the original's table gives nothing.
    #[test]
    fn a_message_nobody_knows_has_no_route() {
        assert!(command_route("dance").is_none());
        assert!(request_route("dance").is_none());
    }
}

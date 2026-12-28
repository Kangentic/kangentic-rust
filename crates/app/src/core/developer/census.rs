//! Who holds the computer's memory, asked on demand. The process with the terminals counts it, and only on Windows.

use std::path::Path;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_config::databases::Databases;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::host_memory_census::{
    CensusReports, CensusTaskStanding, HostMemoryCensusOptions, HostMemoryCensusRequester,
    HostMemoryCensusSendRecord, HostMemoryCensusTaker, classify_task_across_open_projects,
};
use kangentic_diagnostics::process_metrics::AppProcesses;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_pty_host::client::transport::HostTransport;
use kangentic_shared_types::ProcessMetricsProcess;

use super::sessions::SessionsForTools;
use crate::core::tools_here::CoreItself;

/// A census that a developer asks for is reported nowhere.
struct SendsNothing;

impl CensusReports for SendsNothing {
    fn report(&self, _: &Tags) -> bool {
        false
    }

    fn keep_on_scope(&self, _: &Tags) {}

    fn report_failure(&self, _: &Caught) {}
}

struct OwnProcesses(Arc<CoreItself>);

impl AppProcesses for OwnProcesses {
    fn list(&self) -> Vec<ProcessMetricsProcess> {
        self.0.processes.list()
    }
}

fn requester(sessions: Option<&SessionsForTools>) -> Option<HostMemoryCensusRequester> {
    let host = Arc::clone(&sessions?.host);
    host.host_pid()?;
    Some(Arc::new(move |request, patience| {
        let host: &dyn HostTransport = &*host;
        let asked = host.census_host_memory(request, patience);
        Box::pin(async move { asked.await.map_err(|error| caught(&error)) })
    }))
}

fn standing(databases: &Databases, task_id: &str) -> Result<CensusTaskStanding, Caught> {
    let ids = databases.open_project_ids();
    let open: Vec<_> = ids
        .iter()
        .filter_map(|id| databases.open_project(id))
        .collect();
    classify_task_across_open_projects(open.iter().map(|database| &**database), task_id)
        .map_err(|error| caught(&error))
}

pub fn census(
    sessions: Option<SessionsForTools>,
    itself: &Arc<CoreItself>,
    agents: &Arc<AgentRegistry>,
    databases: &Arc<Databases>,
    config_dir: &Path,
) -> HostMemoryCensusTaker {
    let (agents, databases) = (Arc::clone(agents), Arc::clone(databases));
    HostMemoryCensusTaker::new(HostMemoryCensusOptions {
        platform: Platform::current(),
        requester: Box::new(move || requester(sessions.as_ref())),
        processes: Arc::new(OwnProcesses(Arc::clone(itself))),
        agent_process_names: Box::new(move || {
            let names = agents.agent_process_names().into_iter();
            names.map(str::to_owned).collect()
        }),
        classify: Box::new(move |task_id| standing(&databases, task_id)),
        reports: Arc::new(SendsNothing),
        // Only a report writes it, and none is sent.
        send_record: HostMemoryCensusSendRecord::new(
            Arc::new(SystemFiles),
            Box::new(|_, _| Ok(())),
            &config_dir.join("host-memory-census.json").to_string_lossy(),
        ),
        clock: Arc::new(SystemMeasuringClock::default()),
    })
}

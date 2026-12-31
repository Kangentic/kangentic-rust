//! Who holds the computer's memory, asked when it runs low and by a developer. The process with the terminals counts it,
//! and only on Windows.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_config::config::atomic_write_json;
use kangentic_config::databases::Databases;
use kangentic_config::disk::LocalDisk;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::host_memory_census::{
    CensusReports, CensusTaskStanding, HostMemoryCensusOptions, HostMemoryCensusRequester,
    HostMemoryCensusSendRecord, HostMemoryCensusTaker, classify_task_across_open_projects,
};
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_pty_host::client::transport::HostTransport;
use kangentic_pty_host::host_transport::UtilityHostTransport;

use kangentic_diagnostics::process_list::ProcessesOfTheApp;

fn requester(host: Option<&Arc<UtilityHostTransport>>) -> Option<HostMemoryCensusRequester> {
    let host = Arc::clone(host?);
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
    host: Option<Arc<UtilityHostTransport>>,
    agents: &Arc<AgentRegistry>,
    databases: &Arc<Databases>,
    reports: Arc<dyn CensusReports>,
) -> HostMemoryCensusTaker {
    let last_sent = databases
        .paths()
        .config_dir()
        .join("host-memory-census.json");
    let (agents, databases) = (Arc::clone(agents), Arc::clone(databases));
    HostMemoryCensusTaker::new(HostMemoryCensusOptions {
        platform: Platform::current(),
        requester: Box::new(move || requester(host.as_ref())),
        processes: Arc::new(ProcessesOfTheApp::default()),
        agent_process_names: Box::new(move || {
            let names = agents.agent_process_names().into_iter();
            names.map(str::to_owned).collect()
        }),
        classify: Box::new(move |task_id| standing(&databases, task_id)),
        reports,
        // Only a report that went out writes it.
        send_record: HostMemoryCensusSendRecord::new(
            Arc::new(SystemFiles),
            Box::new(|path, value| {
                atomic_write_json(&LocalDisk, path, value).map_err(|error| error.source)
            }),
            &last_sent.to_string_lossy(),
        ),
        clock: Arc::new(SystemMeasuringClock::default()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifacts::design_app::gone::gone;
    use kangentic_analytics::analytics::run_state::Tags;
    use kangentic_database::SystemStamps;
    use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};

    /// Fails the test when a census has something to tell.
    struct NothingToTell;

    impl CensusReports for NothingToTell {
        fn report(&self, tags: &Tags) -> bool {
            panic!("{tags:?}")
        }
        fn keep_on_scope(&self, tags: &Tags) {
            panic!("{tags:?}")
        }
        fn report_failure(&self, error: &Caught) {
            panic!("{error:?}")
        }
    }

    /// Low memory before the first terminal is no failure of the census.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn without_the_process_of_the_terminals_a_census_tells_nothing() {
        let gone = gone().await;
        let (agents, databases) = (&gone.known.registry, &gone.desk.databases);
        let census = census(None, agents, databases, Arc::new(NothingToTell));
        assert!(census.measure().await.unwrap().is_none());
        census.on_spell_start().await;
        let sent = databases.paths().config_dir();
        assert!(!sent.join("host-memory-census.json").exists());
    }

    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_task_is_at_work_only_in_a_working_column_of_an_open_board() {
        let gone = gone().await;
        let (databases, project) = (&gone.desk.databases, &gone.project.id);
        let [to_do, planning] = [0, 1].map(|place| {
            let open = databases.project(project).unwrap();
            let columns = SwimlaneRepository::new(&open, &SystemStamps)
                .list()
                .unwrap();
            let id = &columns[place].id;
            let task = serde_json::json!({ "title": "t", "description": "", "swimlane_id": id });
            let task = serde_json::from_value(task).unwrap();
            let made = TaskRepository::new(&open, &SystemStamps).create(task);
            made.unwrap().id
        });
        let stands = |id: &str| standing(databases, id).unwrap();
        assert_eq!(stands(&to_do), CensusTaskStanding::Terminal);
        assert_eq!(stands(&planning), CensusTaskStanding::MidBoard);
        databases.close_project(project);
        assert_eq!(stands(&planning), CensusTaskStanding::Unknown);
    }
}

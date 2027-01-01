//! What the served build of a task asks of the app: `registerDesignServe`. A Design agent looks at the build.

use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::FutureExt as _;
use kangentic_app_traits::Settings as _;
use kangentic_artifacts::artifacts::outside::{DesignerSessions, ServedBuilds};
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{SwimlaneRepository, TaskRepository};
use kangentic_design_serve::app_deps::{
    DataTapListener, DesignServeApp, DevPortRequest, ExitListener, HostPorts, ServedTask,
};
use kangentic_design_serve::{Answer, DesignServes, ReleaseOutput};
use kangentic_dev_ports::{DevPortRange, LoopbackProbe};
use kangentic_git_core::error::Cause;
use kangentic_pty_sessions::events::{EventKind, ManagerEvent};
use kangentic_remote_hosts::files::host_transfer::{HostAccess as _, ServiceAccess};
use kangentic_shared_types::{
    AppConfigDevServer, BoardServeConfig, SpawnRemote, SpawnSessionInput,
};
use kangentic_workflows::app::{Databases, Projects};

use super::design_app::DesignApp;

/// The core has one set of these. They report their own failures.
pub struct Builds(pub DesignServes);

#[async_trait]
impl ServedBuilds for Builds {
    fn ensure(&self, project_id: &str, task_id: &str) {
        drop(self.0.ensure_design_serve(project_id, task_id));
    }

    async fn stop(&self, task_id: &str) {
        self.0.stop_design_serve(task_id).wait().await;
    }

    async fn stop_of_project(&self, project_id: &str) {
        self.0.stop_design_serves_of_project(project_id).await;
    }
}

fn cause(error: impl Error + Send + Sync + 'static) -> Cause {
    Arc::new(error)
}

fn told(error: impl Error + 'static) -> Cause {
    cause(super::design_app::failed(&error))
}

struct PortsOnHost(ServiceAccess);

impl HostPorts for PortsOnHost {
    fn listening_ports(&self) -> Answer<'_, Vec<u16>> {
        Box::pin(self.0.listening_ports().map(|ports| ports.map_err(cause)))
    }
}

impl DesignServeApp for DesignApp {
    fn serve_for_path(&self, project_path: &str) -> Result<Option<BoardServeConfig>, Cause> {
        Ok(self
            .0
            .settings
            .board_files
            .serve_for_path(Path::new(project_path)))
    }

    fn project_path_of(&self, project_id: &str) -> Result<Option<String>, Cause> {
        let project = Projects::get(&self.0.projects, project_id).map_err(told)?;
        Ok(project.map(|project| project.path))
    }

    fn task_of(&self, project_id: &str, task_id: &str) -> Result<Option<ServedTask>, Cause> {
        let connection = Databases::get(&self.0.projects, project_id).map_err(told)?;
        let task = TaskRepository::new(&connection, &SystemStamps).get_by_id(task_id);
        let Some(task) = task.map_err(told)? else {
            return Ok(None);
        };
        let lane = SwimlaneRepository::new(&connection, &SystemStamps).get_by_id(&task.swimlane_id);
        Ok(Some(ServedTask {
            lane_role: lane
                .map_err(told)?
                .and_then(|lane| lane.role)
                .and_then(|role| role.known()),
            swimlane_id: task.swimlane_id,
            worktree_path: task.worktree_path,
        }))
    }

    fn is_remote_project(&self, project_id: &str) -> Result<bool, Cause> {
        let project = Projects::get(&self.0.projects, project_id).map_err(told)?;
        Ok(project.is_some_and(|project| project.remote.flatten().is_some()))
    }

    fn dev_server_config(&self, project_path: Option<&str>) -> Result<AppConfigDevServer, Cause> {
        let settings = self.0.settings.effective(project_path);
        Ok(settings.dev_server.unwrap_or_default())
    }

    fn dev_ports_for_task(&self, ledger_key: &str) -> Vec<u16> {
        kangentic_dev_ports::get_dev_ports_for_task(&self.0.ports, ledger_key)
    }

    fn reserve_dev_ports(&self, request: DevPortRequest) -> Answer<'_, Vec<u16>> {
        Box::pin(async move {
            let wanted = kangentic_dev_ports::DevPortRequest {
                project_id: &request.project_id,
                task_id: &request.ledger_key,
                count: request.count,
                range: DevPortRange {
                    start: request.range.port_range_start,
                    end: request.range.port_range_end,
                },
                taken_on_host: request.taken_on_host.as_ref(),
            };
            let reserving =
                kangentic_dev_ports::reserve_dev_ports(&self.0.ports, &LoopbackProbe, wanted);
            reserving.await.map_err(cause)
        })
    }

    fn release_dev_port_for_task(&self, ledger_key: &str) {
        kangentic_dev_ports::release_dev_port_for_task(&self.0.ports, ledger_key);
    }

    fn host_of_project(&self, project_id: &str) -> Result<Option<String>, Cause> {
        let Some(hosting) = self.0.hosts.get() else {
            return Ok(None);
        };
        hosting.forwards.host_of_project(project_id).map_err(cause)
    }

    fn sync_port_forwards(&self) -> Answer<'_, ()> {
        Box::pin(async {
            if let Some(hosting) = self.0.hosts.get() {
                hosting.forwards.sync_now().await;
            }
            Ok(())
        })
    }

    fn host_access_for(&self, host_id: &str) -> Option<Arc<dyn HostPorts>> {
        Some(Arc::new(PortsOnHost(self.0.hosts.access(host_id)?)))
    }

    fn resolve_shell_remote<'a>(
        &'a self,
        project_path: &'a str,
        cwd: &'a str,
    ) -> Answer<'a, Option<SpawnRemote>> {
        let asking = self.0.hosts.shell_remote(project_path, cwd);
        Box::pin(asking.map(|place| place.map_err(cause)))
    }

    fn shell(&self) -> Answer<'_, String> {
        Box::pin(self.shell_of_app().map(Ok))
    }

    fn spawn_session(&self, input: SpawnSessionInput) -> Answer<'_, ()> {
        let starting = self.try_later(move |desk| desk.spawn(input));
        Box::pin(async move { starting.await.map(drop).map_err(cause) })
    }

    fn subscribe_data_tap(&self, session_id: &str) -> ReleaseOutput {
        let id = session_id.to_owned();
        let number = self
            .0
            .desk
            .ask(move |desk| desk.taps.keep(desk.manager.tap_output(&id)));
        let desk = self.0.desk.clone();
        Box::new(move || {
            if let Some(number) = number {
                desk.tell(move |desk| drop(desk.taps.take(number)));
            }
        })
    }

    fn end_shell_pane<'a>(&'a self, session_id: &'a str) -> Answer<'a, ()> {
        let id = session_id.to_owned();
        let ending = self.later(move |desk| desk.manager.end_shell_pane(&id).boxed_local());
        Box::pin(ending.map(|_| Ok(())))
    }

    fn close_design_browser_on_server(&self, task_id: &str, served_url: &str) {
        if let Some(browser) = self.0.browser.get() {
            browser.close_on_server(task_id, served_url);
        }
    }

    fn on_exit(&self, listener: ExitListener) {
        self.hear(EventKind::Exit, move |event| {
            if let ManagerEvent::Exit {
                session_id,
                exit_code,
                ..
            } = event
            {
                listener(session_id, Some(*exit_code));
            }
        });
    }

    fn on_data_tap(&self, listener: DataTapListener) {
        self.hear(EventKind::DataTap, move |event| {
            if let ManagerEvent::DataTap {
                session_id, data, ..
            } = event
            {
                listener(session_id, data);
            }
        });
    }
}

impl DesignApp {
    async fn shell_of_app(&self) -> String {
        DesignerSessions::shell(self).await
    }

    /// Listens until the core ends, as the original does.
    fn hear(&self, kind: EventKind, listener: impl Fn(&ManagerEvent) + Send + 'static) {
        self.0.sessions.0.tell(move |manager| {
            std::mem::forget(manager.events().on(kind, listener));
        });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use kangentic_shared_types::SwimlaneRole;
    use serde_json::json;

    use super::*;
    use crate::artifacts::design_app::gone::{Gone, gone};

    /// A build served from the wrong folder shows the Design agent another task's work.
    // runs-here: it makes the parts that know the agents, and starts none of them.
    #[tokio::test]
    async fn a_build_is_served_from_the_folder_and_the_ports_of_its_task() {
        let Gone { app, project, .. } = &gone().await;
        let task = {
            let database = Databases::get(&app.0.projects, &project.id).unwrap();
            let columns = SwimlaneRepository::new(&database, &SystemStamps);
            let column = columns.list_home().unwrap().remove(0);
            let input = json!({ "title": "Paint", "description": "", "swimlane_id": column.id });
            let input = serde_json::from_value(input).unwrap();
            let tasks = TaskRepository::new(&database, &SystemStamps);
            let task = tasks.create(input).unwrap();
            let sql = "UPDATE tasks SET worktree_path = '/worktree' WHERE id = ?1";
            database.execute(sql, [&task.id]).unwrap();
            task
        };
        let expected = ServedTask {
            swimlane_id: task.swimlane_id,
            worktree_path: Some("/worktree".to_owned()),
            lane_role: Some(SwimlaneRole::Todo),
        };
        assert_eq!(app.task_of(&project.id, &task.id).unwrap(), Some(expected));
        assert_eq!(app.task_of(&project.id, "unknown").unwrap(), None);
        let path = app.project_path_of(&project.id).unwrap();
        assert_eq!(path.as_ref(), Some(&project.path));
        assert_eq!(app.project_path_of("unknown").unwrap(), None);
        assert!(!app.is_remote_project(&project.id).unwrap());

        let request = DevPortRequest {
            project_id: project.id.clone(),
            ledger_key: "build".to_owned(),
            count: 2,
            range: AppConfigDevServer {
                port_range_start: Some(47_100.into()),
                port_range_end: Some(47_199.into()),
            },
            taken_on_host: Some(HashSet::from([47_100])),
        };
        let ports = app.reserve_dev_ports(request).await.unwrap();
        assert_eq!(ports.len(), 2);
        assert!(ports.iter().all(|port| (47_101..=47_199).contains(port)));
        assert_eq!(app.dev_ports_for_task("build"), ports);
        assert!(app.dev_ports_for_task("another").is_empty());
        app.release_dev_port_for_task("build");
        assert!(app.dev_ports_for_task("build").is_empty());
    }

    // runs-here: its desk is gone, so what it asks to start is refused.
    #[tokio::test]
    async fn a_core_that_ends_serves_no_build_and_knows_no_host() {
        let Gone { app, project, .. } = &gone().await;
        let input = json!({
            "taskId": "task", "projectId": project.id, "command": "serve", "cwd": project.path,
            "startPath": "shell_pane",
        });
        let started = app.spawn_session(serde_json::from_value(input).unwrap());
        assert_eq!(
            started.await.unwrap_err().to_string(),
            "Kangentic is closing."
        );
        assert_eq!(DesignServeApp::shell(app).await.unwrap(), "");
        app.end_shell_pane("session").await.unwrap();

        assert_eq!(app.host_of_project(&project.id).unwrap(), None);
        assert!(app.host_access_for("host").is_none());
        app.sync_port_forwards().await.unwrap();
        let place = app.resolve_shell_remote(&project.path, &project.path).await;
        assert!(place.unwrap().is_none());
    }
}

//! The projects and the hosts they can be on.

use std::cell::Cell;
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    BoardsByProject, CreatedProjectBoard, PausedTasksByProject, Project, ProjectBoardCreateInput,
    ProjectBoardDeleteResult, ProjectCreateInput, ProjectDeleteResult, ProjectEnsureGitResult,
    ProjectGroup, ProjectGroupCreateInput, ProjectOpenByPathOverrides, ProjectPathProbe,
    ProjectRelocateOptions, ProjectRelocateResult, RenamedProjectBoard, ReorderedProjectBoards,
    SshClearHostDataResult, SshClientStatus, SshConfigHost, SshDetectClientOptions,
    SshDirectoryListing, SshHostAddInput, SshHostKeyProbe, SshHostProgram, SshHostStatus,
    SshHostUpdateInput, SshRemoteFolderProbe,
};
use kangentic_ui_stores::projects::{
    OpenProjectOutcome, PausedTasks, ProjectWindow, ProjectsState, merge_by_project,
};
use kangentic_ui_stores::ssh::{SshState, SshWindow};
use kangentic_ui_stores::window::{Answer, Window as _};
use kangentic_ui_stores::{Running, Shared, start};
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, or_error, read, rows_since};
use crate::recorded;
use crate::stage::Stage;

/// An action whose result the original gives back as nothing.
fn done<T: 'static>(work: Running<Result<T, CaughtError>>) -> Gave {
    or_error(async { work.await.map(drop) })
}

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    act_on_projects(stage, name, given).or_else(|| act_on_hosts(stage, name, given))
}

/// Has every project that goes away say so in the log, as the recorder does.
pub fn log_ended_terminals(stage: &Stage) {
    let window = Rc::clone(&stage.window);
    stage.projects.session_hooks().register(move |project_id| {
        window
            .log
            .borrow_mut()
            .push(json!(["end terminals", project_id]));
        start(|rest| window.spawn(rest), async { Ok(()) })
    });
}

fn act_on_projects(Stage { projects, .. }: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "projects.loadProjects" => later(projects.load_projects()),
        "projects.createProject" => or_error(projects.create_project(&given.at(0))),
        "projects.deleteProject" => or_error(projects.delete_project(given.text(0))),
        "projects.openProject" => later(projects.open_project(given.text(0))),
        "projects.openProjectByPath" => {
            or_error(projects.open_project_by_path(given.text(0), given.at(1)))
        }
        "projects.probePath" => or_error(projects.probe_path(given.text(0))),
        "projects.ensureGit" => or_error(projects.ensure_git(given.text(0))),
        "projects.reorderProjects" => later(projects.reorder_projects(given.at(0))),
        "projects.renameProject" => later(projects.rename_project(given.text(0), given.text(1))),
        "projects.relocateProject" => {
            or_error(projects.relocate_project(given.text(0), given.text(1), given.at(2)))
        }
        "projects.setMissingPathProject" => {
            nothing(projects.set(|state| state.set_missing_path_project(given.at(0))))
        }
        "projects.setProjectGroup" => {
            later(projects.set_project_group(given.text(0), given.maybe_text(1)))
        }
        "projects.setDefaultAgent" => {
            or_error(projects.set_default_agent(given.text(0), given.text(1)))
        }
        "projects.setDefaultModel" => {
            or_error(projects.set_default_model(given.text(0), given.maybe_text(1)))
        }
        "projects.setDefaultEffort" => {
            or_error(projects.set_default_effort(given.text(0), given.maybe_text(1)))
        }
        "projects.loadCurrent" => later(projects.load_current()),
        "projects.settleOpenProject" => later(projects.settle_open_project()),
        "projects.loadPausedTasks" => later(projects.load_paused_tasks()),
        "projects.applyPausedTasks" => {
            nothing(projects.set(|state| state.apply_paused_tasks(given.at(0))))
        }
        "projects.loadProjectBoards" => later(projects.load_boards()),
        "projects.applyProjectBoards" => {
            nothing(projects.set(|state| state.apply_boards(given.at(0))))
        }
        "projects.createBoard" => or_error(projects.create_board(given.text(0), &given.at(1))),
        "projects.renameBoard" => {
            or_error(projects.rename_board(given.text(0), given.text(1), given.text(2)))
        }
        "projects.reorderBoards" => {
            let ids: Vec<String> = given.at(1);
            or_error(projects.reorder_boards(given.text(0), &ids))
        }
        "projects.deleteBoard" => or_error(projects.delete_board(given.text(0), given.text(1))),
        "projects.loadGroups" => later(projects.load_groups()),
        "projects.createGroup" => or_error(projects.create_group(&given.at(0))),
        "projects.updateGroup" => or_error(projects.update_group(given.text(0), given.text(1))),
        "projects.deleteGroup" => or_error(projects.delete_group(given.text(0))),
        "projects.reorderGroups" => later(projects.reorder_groups(given.at(0))),
        "projects.toggleGroupCollapsed" => later(projects.toggle_group_collapsed(given.text(0))),
        _ => return None,
    })
}

pub fn project_rows(now: &ProjectsState, before: &ProjectsState, field: &str) -> Option<Value> {
    match field {
        "projects" => Some(rows_since(&now.projects, &before.projects, |project| {
            &project.id
        })),
        "groups" => Some(rows_since(&now.groups, &before.groups, |group| &group.id)),
        _ => None,
    }
}

fn act_on_hosts(Stage { ssh, .. }: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "ssh.openAddProjectChooser" => {
            nothing(ssh.set(|state| {
                state.open_add_project_chooser(given.maybe_text(0).map(str::to_owned))
            }))
        }
        "ssh.openAddRemoteProject" => nothing(ssh.set(|state| {
            state.open_add_remote_project(given.text(0), given.maybe_text(1).map(str::to_owned))
        })),
        "ssh.closeAddProjectDialog" => nothing(ssh.set(SshState::close_add_project_dialog)),
        "ssh.loadHosts" => later(ssh.load_hosts()),
        "ssh.loadClient" => later(ssh.load_client(given.at(0))),
        "ssh.addHost" => or_error(ssh.add_host(&given.at(0))),
        "ssh.removeHost" => or_error(ssh.remove_host(given.text(0))),
        "ssh.clearHostData" => or_error(ssh.clear_host_data(given.text(0))),
        "ssh.updateHost" => or_error(ssh.update_host(given.text(0), &given.at(1))),
        "ssh.reconnectHost" => done(ssh.reconnect_host(given.text(0))),
        "ssh.trustNewKey" => done(ssh.trust_new_key(given.text(0), given.text(1))),
        "ssh.probeHostKey" => or_error(ssh.probe_host_key(given.text(0))),
        "ssh.listConfigHosts" => or_error(ssh.list_config_hosts()),
        "ssh.checkKeyFile" => or_error(ssh.check_key_file(given.text(0))),
        "ssh.probeChangedKey" => or_error(ssh.probe_changed_key(given.text(0))),
        "ssh.hostProgram" => or_error(ssh.host_program(given.text(0))),
        "ssh.probeRemoteFolder" => or_error(ssh.probe_remote_folder(given.text(0), given.text(1))),
        "ssh.listDirectories" => or_error(ssh.list_directories(given.text(0), given.text(1))),
        _ => return None,
    })
}

recorded! {
    projects "projects",
    a_deleted_project_leaves_nothing_of_its_boards "newer/deleted-project",
    the_boards_of_every_project "newer/project-boards",
    a_changed_board_is_read_again "newer/changed-boards",
    ssh "ssh",
}

/// The recordings are of 0.74.0, which has no such answer. Its row stays listed until the deletion ends, so a new list would say
/// nothing.
#[test]
fn a_project_that_is_being_deleted_is_said_to_be_and_the_list_is_not_read_again() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let stage = Stage::new(&window, &Value::Null);
    let outcome = Rc::new(Cell::new(None));
    let (opens, ended) = (stage.projects.open_project("p"), Rc::clone(&outcome));
    window.spawn(Box::pin(async move { ended.set(Some(opens.await)) }));
    window.run();
    let why = "Error invoking remote method 'project:open': RefusalError: PROJECT_BEING_DELETED:p";
    window.settle_call("projects.open", 0, Err(why.to_owned()));
    window.run();

    assert!(matches!(outcome.take(), Some(OpenProjectOutcome::Failed)));
    let toasts = stage.toasts.get();
    let told = toasts
        .toasts
        .iter()
        .map(|toast| (&*toast.title, &*toast.message));
    assert_eq!(
        told.collect::<Vec<_>>(),
        [("Couldn't open project", "This project is being deleted.")]
    );
    assert_eq!(
        *window.log.borrow(),
        [json!(["call", "projects.open", "p"])]
    );
}

/// The identity cases of `tests/unit/project-store-paused-tasks.test.ts`: the sidebar draws a project's row
/// again only when its own list is another one.
#[test]
fn a_project_whose_paused_tasks_did_not_change_keeps_its_list() {
    let tasks = |title: &str| json!([{ "taskId": "t", "displayId": 1, "title": title, "columnName": "Planning", "suspendedBy": "user" }]);
    let read_all = |value: Value| read::<PausedTasksByProject>(value);
    let previous: PausedTasks = Shared::new(
        read_all(json!({ "a": tasks("One"), "b": tasks("Two") }))
            .into_iter()
            .map(|(id, tasks)| (id, Shared::new(tasks)))
            .collect::<IndexMap<_, _>>(),
    );

    let same = merge_by_project(
        &previous,
        read_all(json!({ "a": tasks("One"), "b": tasks("Two") })),
    );
    assert!(same == previous);

    let renamed = merge_by_project(
        &previous,
        read_all(json!({ "a": tasks("Renamed"), "b": tasks("Two") })),
    );
    assert!(renamed != previous && renamed["a"] != previous["a"]);
    assert!(renamed["b"] == previous["b"]);

    let dropped = merge_by_project(&previous, read_all(json!({ "a": tasks("One") })));
    assert!(dropped.len() == 1 && dropped["a"] == previous["a"]);
}

impl ProjectWindow for FakeWindow {
    fn list_projects(&self) -> Answer<Vec<Project>> {
        self.call("projects.list", Vec::new())
    }

    fn create_project(&self, input: &ProjectCreateInput) -> Answer<Project> {
        self.call("projects.create", vec![json!(input)])
    }

    fn delete_project(&self, id: &str) -> Answer<ProjectDeleteResult> {
        self.call("projects.delete", vec![json!(id)])
    }

    fn open_project(&self, id: &str) -> Answer<()> {
        self.call("projects.open", vec![json!(id)])
    }

    fn open_project_row(&self) -> Answer<Option<Project>> {
        self.call("projects.getCurrent", Vec::new())
    }

    fn open_project_by_path(
        &self,
        path: &str,
        overrides: Option<&ProjectOpenByPathOverrides>,
    ) -> Answer<Project> {
        self.call("projects.openByPath", vec![json!(path), json!(overrides)])
    }

    fn probe_project_path(&self, path: &str) -> Answer<ProjectPathProbe> {
        self.call("projects.probePath", vec![json!(path)])
    }

    fn ensure_git(&self, path: &str) -> Answer<ProjectEnsureGitResult> {
        self.call("projects.ensureGit", vec![json!(path)])
    }

    fn reorder_projects(&self, ids: &[String]) -> Answer<()> {
        self.call("projects.reorder", vec![json!(ids)])
    }

    fn rename_project(&self, id: &str, name: &str) -> Answer<Project> {
        self.call("projects.rename", vec![json!(id), json!(name)])
    }

    fn relocate_project(
        &self,
        id: &str,
        path: &str,
        options: Option<ProjectRelocateOptions>,
    ) -> Answer<ProjectRelocateResult> {
        self.call(
            "projects.relocate",
            vec![json!(id), json!(path), json!(options)],
        )
    }

    fn set_project_group(&self, id: &str, group_id: Option<&str>) -> Answer<()> {
        self.call_with_null("projects.setGroup", vec![json!(id), json!(group_id)])
    }

    fn set_project_agent(&self, id: &str, agent: &str) -> Answer<Option<Project>> {
        self.call("projects.setDefaultAgent", vec![json!(id), json!(agent)])
    }

    fn set_project_model(&self, id: &str, model: Option<&str>) -> Answer<Option<Project>> {
        self.call_with_null("projects.setDefaultModel", vec![json!(id), json!(model)])
    }

    fn set_project_effort(&self, id: &str, effort: Option<&str>) -> Answer<Option<Project>> {
        self.call_with_null("projects.setDefaultEffort", vec![json!(id), json!(effort)])
    }

    fn paused_tasks(&self) -> Answer<PausedTasksByProject> {
        self.call("projects.pausedTasks", Vec::new())
    }

    fn list_boards(&self) -> Answer<BoardsByProject> {
        self.call("projectBoards.list", Vec::new())
    }

    fn create_board(
        &self,
        project_id: &str,
        input: &ProjectBoardCreateInput,
    ) -> Answer<CreatedProjectBoard> {
        self.call(
            "projectBoards.create",
            vec![json!(project_id), json!(input)],
        )
    }

    fn rename_board(
        &self,
        project_id: &str,
        board_id: &str,
        name: &str,
    ) -> Answer<RenamedProjectBoard> {
        let asked = vec![json!(project_id), json!(board_id), json!(name)];
        self.call("projectBoards.rename", asked)
    }

    fn reorder_boards(&self, project_id: &str, ids: &[String]) -> Answer<ReorderedProjectBoards> {
        self.call("projectBoards.reorder", vec![json!(project_id), json!(ids)])
    }

    fn delete_board(&self, project_id: &str, board_id: &str) -> Answer<ProjectBoardDeleteResult> {
        self.call(
            "projectBoards.delete",
            vec![json!(project_id), json!(board_id)],
        )
    }

    fn list_groups(&self) -> Answer<Vec<ProjectGroup>> {
        self.call("projectGroups.list", Vec::new())
    }

    fn create_group(&self, input: &ProjectGroupCreateInput) -> Answer<ProjectGroup> {
        self.call("projectGroups.create", vec![json!(input)])
    }

    fn update_group(&self, id: &str, name: &str) -> Answer<ProjectGroup> {
        self.call("projectGroups.update", vec![json!(id), json!(name)])
    }

    fn delete_group(&self, id: &str) -> Answer<()> {
        self.call("projectGroups.delete", vec![json!(id)])
    }

    fn reorder_groups(&self, ids: &[String]) -> Answer<()> {
        self.call("projectGroups.reorder", vec![json!(ids)])
    }

    fn set_group_collapsed(&self, id: &str, collapsed: bool) -> Answer<()> {
        self.call(
            "projectGroups.setCollapsed",
            vec![json!(id), json!(collapsed)],
        )
    }
}

impl SshWindow for FakeWindow {
    fn detect_ssh_client(
        &self,
        options: Option<SshDetectClientOptions>,
    ) -> Answer<SshClientStatus> {
        self.call("ssh.detectClient", vec![json!(options)])
    }

    fn list_ssh_hosts(&self) -> Answer<Vec<SshHostStatus>> {
        self.call("ssh.listHosts", Vec::new())
    }

    fn probe_host_key(&self, destination: &str) -> Answer<SshHostKeyProbe> {
        self.call("ssh.probeHostKey", vec![json!(destination)])
    }

    fn list_ssh_config_hosts(&self) -> Answer<Vec<SshConfigHost>> {
        self.call("ssh.listConfigHosts", Vec::new())
    }

    fn add_ssh_host(&self, input: &SshHostAddInput) -> Answer<SshHostStatus> {
        self.call("ssh.addHost", vec![json!(input)])
    }

    fn remove_ssh_host(&self, host_id: &str) -> Answer<()> {
        self.call("ssh.removeHost", vec![json!(host_id)])
    }

    fn clear_ssh_host_data(&self, host_id: &str) -> Answer<SshClearHostDataResult> {
        self.call("ssh.clearHostData", vec![json!(host_id)])
    }

    fn update_ssh_host(&self, host_id: &str, input: &SshHostUpdateInput) -> Answer<SshHostStatus> {
        self.call("ssh.updateHost", vec![json!(host_id), json!(input)])
    }

    fn reconnect_ssh_host(&self, host_id: &str) -> Answer<SshHostStatus> {
        self.call("ssh.reconnectHost", vec![json!(host_id)])
    }

    fn ssh_host_program(&self, host_id: &str) -> Answer<SshHostProgram> {
        self.call("ssh.hostProgram", vec![json!(host_id)])
    }

    fn check_key_file(&self, path: &str) -> Answer<()> {
        self.call("ssh.checkKeyFile", vec![json!(path)])
    }

    fn probe_changed_key(&self, host_id: &str) -> Answer<SshHostKeyProbe> {
        self.call("ssh.probeChangedKey", vec![json!(host_id)])
    }

    fn trust_new_key(&self, host_id: &str, shown_fingerprint: &str) -> Answer<SshHostStatus> {
        self.call(
            "ssh.trustNewKey",
            vec![json!(host_id), json!(shown_fingerprint)],
        )
    }

    fn probe_remote_folder(&self, host_id: &str, path: &str) -> Answer<SshRemoteFolderProbe> {
        self.call("ssh.probeRemoteFolder", vec![json!(host_id), json!(path)])
    }

    fn list_remote_directories(&self, host_id: &str, path: &str) -> Answer<SshDirectoryListing> {
        self.call("ssh.listDirectories", vec![json!(host_id), json!(path)])
    }
}

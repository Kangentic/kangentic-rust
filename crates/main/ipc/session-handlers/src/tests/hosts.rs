//! What `fixtures/record/hosts.ts` records of the projects of a host.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_database::Stamps;
use kangentic_remote_hosts::ssh::ssh_host_admin::{AdminProjects, RemoveProjectFolder};
use kangentic_shared_types::Project;
use serde::Deserialize;
use serde_json::{Value, json};

use super::bench::{Answer, Bench, NOW, Values, replay};
use super::typed;
use super::world::{FakeApp, World};
use crate::app::Failure;
use crate::app_thread::app_thread;
use crate::ssh_hosts::{
    AppHostProjects, FolderRemoval, HostProjects, HostedProjects, ListTaskIds, remote_projects_root,
};
use crate::task_parts::Work;

#[derive(Deserialize)]
struct HostWorld {
    #[serde(flatten)]
    world: World,
    #[serde(default)]
    files: IndexMap<String, String>,
}

struct Hosted(Rc<FakeApp>);

impl HostedProjects for Hosted {
    fn on_host(&self, host_id: &str) -> Result<Vec<Project>, Failure> {
        let projects: Option<Vec<Project>> = typed(self.0.ask("on-host", json!([host_id]))?);
        Ok(projects.unwrap_or_default())
    }

    fn delete(&self, project_id: &str) -> Result<(), Failure> {
        self.0.ask("delete-project", json!([project_id])).map(drop)
    }

    fn clean_up(&self, project: &Project) -> Work<'static, FolderRemoval> {
        let cleaning = self
            .0
            .later("clean-up-project", json!([project.id, project.path]));
        let (fake, path) = (self.0.clone(), project.path.clone());
        Box::pin(async move {
            let left = cleaning.await?;
            let removal: FolderRemoval = Box::pin(async move {
                Ok(typed(
                    fake.later("remove-folder", json!([path, left])).await?,
                ))
            });
            Ok(removal)
        })
    }

    fn suspend(&self, project: &Project, list_task_ids: ListTaskIds) -> Work<'static, ()> {
        let (fake, project_id) = (self.0.clone(), project.id.clone());
        Box::pin(async move {
            let suspending = fake.later("suspend", json!([project_id, list_task_ids()?]));
            suspending.await.map(drop)
        })
    }

    fn take_out_of_app(&self, project: &Project) {
        self.0.tell("take-out", json!([project.id]))
    }

    fn reveal(&self, host_id: &str) -> Work<'static, ()> {
        let revealing = self.0.later("reveal", json!([host_id]));
        Box::pin(async move { revealing.await.map(drop) })
    }
}

/// Ids that count up from 1, on any thread.
#[derive(Default)]
pub(super) struct Counted(AtomicU32);

impl Stamps for Counted {
    fn now(&self) -> String {
        NOW.to_owned()
    }

    fn new_id(&self) -> String {
        let number = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        format!("00000000-0000-4000-8000-{number:012}")
    }
}

struct App {
    projects: AppHostProjects,
    removals: Rc<RefCell<VecDeque<RemoveProjectFolder>>>,
    files: Arc<Mutex<Vec<String>>>,
    folder: tempfile::TempDir,
    _app: Rc<HostProjects>,
}

/// A path in the folder of this test, as the recording has it.
fn recorded(path: &str, paths: &AppPaths) -> String {
    let inside = path.strip_prefix(&*paths.config_dir().to_string_lossy());
    format!("/config{}", inside.unwrap().replace('\\', "/"))
}

fn app(bench: &Rc<Bench>, world: HostWorld) -> App {
    let fake = FakeApp::new(bench, world.world);
    let folder = tempfile::tempdir().unwrap();
    let in_folder = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(in_folder("data")),
        app_data: Some(in_folder("settings")),
        home: in_folder("home"),
    })
    .unwrap();
    let app = Rc::new(HostProjects {
        projects: Rc::new(Hosted(fake.clone())),
        repos: fake.repos(),
        sessions: fake.clone(),
        window: fake,
        background: bench.clone(),
    });
    let (thread, jobs) = app_thread();
    crate::app::Background::spawn(&**bench, Box::pin(jobs.serve(&app)));
    let files = Arc::new(Mutex::new(world.files.into_keys().collect::<Vec<_>>()));
    let (disk, places) = (files.clone(), paths.clone());
    App {
        projects: AppHostProjects {
            app: thread,
            paths,
            stamps: Arc::new(Counted::default()),
            remove_mirror: Arc::new(move |folder| {
                let inside = format!("{}/", recorded(folder, &places));
                disk.lock()
                    .unwrap()
                    .retain(|file| !file.starts_with(&inside));
                Box::pin(async { Ok(()) })
            }),
        },
        removals: Rc::default(),
        files,
        folder,
        _app: app,
    }
}

fn call(app: &App, method: &str, values: &Values<'_>) -> Answer {
    let projects = &app.projects;
    let nothing = |()| Value::Null;
    match method {
        "places" => {
            assert!(app.folder.path().exists());
            let of = |path: &str| recorded(path, &projects.paths);
            let root = remote_projects_root(&projects.paths);
            Answer::Now(Ok(
                json!({ "root": of(&root), "folder": of(&projects.new_shell_folder()) }),
            ))
        }
        "list" => {
            let listed = projects.list_on_host(&values.text(0));
            Answer::Now(listed.map(|listed| json!(listed)).map_err(Failure::from))
        }
        "live" => {
            let is_live = projects.has_live_sessions(&values.text(0));
            Answer::Now(is_live.map(|is_live| json!(is_live)).map_err(Failure::from))
        }
        "changed" => {
            projects.projects_changed();
            Answer::Nothing
        }
        "hide" => {
            projects.hide_project(&values.get(0)).unwrap();
            Answer::Nothing
        }
        "files" => Answer::Now(Ok(json!(*app.files.lock().unwrap()))),
        "remove" => {
            let (removing, removals) = (
                projects.remove_project(&values.get(0)),
                app.removals.clone(),
            );
            Answer::later(async move {
                let removal = removing.await?;
                removals.borrow_mut().push_back(removal);
                Ok(Value::Null)
            })
        }
        "remove-its-folder" => {
            let removing = app.removals.borrow_mut().pop_front().unwrap()();
            Answer::later(async move { Ok(json!(removing.await?)) })
        }
        "suspend" => {
            let suspending = projects.suspend_project_sessions(&values.get(0));
            Answer::later(async move { Ok(suspending.await.map(nothing)?) })
        }
        "reveal" => {
            let revealing = projects.reveal_projects(&values.text(0));
            Answer::later(async move { Ok(revealing.await.map(nothing)?) })
        }
        "remove-mirror" => {
            let removing = projects.remove_home_mirror(&values.text(0));
            Answer::later(async move { Ok(removing.await.map(nothing)?) })
        }
        other => panic!("the recordings have no {other}"),
    }
}

#[test]
fn does_to_the_projects_of_a_host_what_its_settings_ask() {
    replay("host-projects", app, call);
}

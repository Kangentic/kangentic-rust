//! A program with one project and the mocks of its agents, as most files here begin.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::board::{column_id, create_project, create_task, move_task, set_default_agent, task_id};
use crate::folders::{Data, Project, mock};
use crate::page::Page;
use crate::program::{App, Start};

/// The settings that name a mock for each of these agents. All work in the project's own folder, so nobody waits for a work tree.
pub fn settings(agents: &[&str], permission_mode: &str) -> Value {
    let paths: Map<String, Value> = agents
        .iter()
        .map(|agent| ((*agent).to_owned(), json!(mock(&format!("mock-{agent}")))))
        .collect();
    json!({
        "agent": { "cliPaths": paths, "permissionMode": permission_mode, "maxConcurrentSessions": 5 },
        "git": { "worktreesEnabled": false },
    })
}

/// A program that runs, with its main page, its project and its data. They end in this order.
pub struct Desk {
    pub page: Page,
    _app: App,
    pub project: Project,
    pub data: Data,
}

impl Desk {
    /// `name` is that of its folders. The first of the agents gets the tasks.
    #[track_caller]
    pub fn start(name: &str, agents: &[&str], permission_mode: &str) -> Self {
        Self::start_with(name, agents, permission_mode, &[])
    }

    /// The same, and the program and its agents find these variables.
    #[track_caller]
    pub fn start_with(
        name: &str,
        agents: &[&str],
        permission_mode: &str,
        environment: &[(&str, &str)],
    ) -> Self {
        let data = Data::new(name);
        let project = Project::new(name);
        data.write_settings(&settings(agents, permission_mode));
        let how = Start {
            environment,
            ..Start::default()
        };
        let app = App::start_with(&data, &how);
        create_project(&app, &project);
        let page = app.page();
        // A project has Claude until somebody says otherwise.
        if let Some(agent) = agents.first().filter(|agent| **agent != "claude") {
            set_default_agent(&page, agent);
        }
        Self {
            page,
            _app: app,
            project,
            data,
        }
    }

    /// Makes a task and moves it to Planning, where its agent starts. Gives back the task's id.
    #[track_caller]
    pub fn plan(&self, title: &str, description: &str) -> String {
        create_task(&self.page, title, description);
        let task = task_id(&self.page, title);
        move_task(&self.page, &task, &column_id(&self.page, "Planning"));
        task
    }

    fn sessions(&self) -> PathBuf {
        self.project.path().join(".kangentic/sessions")
    }

    /// Where the files of a session lie.
    pub fn session_folder(&self, session: &str) -> PathBuf {
        self.sessions().join(session)
    }

    /// The file of this name that was written last, of those that the sessions have.
    pub fn newest_of_sessions(&self, name: &str) -> Option<PathBuf> {
        let folders = fs::read_dir(self.sessions()).ok()?;
        let files = folders.flatten().map(|folder| folder.path().join(name));
        files
            .filter_map(|file| Some((fs::metadata(&file).ok()?.modified().ok()?, file)))
            .max()
            .map(|(_, file)| file)
    }
}

/// Adds an event as the hook of an agent does. The mocks run no hooks.
pub fn write_event(file: &Path, mut event: Value) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock after 1970");
    event["ts"] = json!(u64::try_from(now.as_millis()).expect("a time of today"));
    fs::create_dir_all(file.parent().expect("a file in a folder")).expect("the session's folder");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .expect("the file of events");
    writeln!(file, "{event}").expect("an event");
}

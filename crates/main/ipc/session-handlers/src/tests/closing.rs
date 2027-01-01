//! What the SSH settings are told about a host's projects once the app is no longer there to be asked.

use std::sync::Arc;

use futures_util::FutureExt as _;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_remote_hosts::ssh::ssh_host_admin::AdminProjects;

use super::hosts::Counted;
use crate::app_thread::app_thread;
use crate::ssh_hosts::{AppHostProjects, HostProjects};

#[test]
fn a_closing_app_refuses_what_is_asked_about_a_hosts_projects() {
    let folder = tempfile::tempdir().unwrap();
    let in_folder = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(in_folder("data")),
        app_data: Some(in_folder("settings")),
        home: in_folder("home"),
    })
    .unwrap();
    // No app is served on this handle.
    let (thread, _jobs) = app_thread::<HostProjects>();
    let projects = AppHostProjects {
        app: thread,
        paths,
        stamps: Arc::new(Counted::default()),
        remove_mirror: Arc::new(|_| Box::pin(async { Ok(()) })),
    };
    let closing = |error: String| assert!(error.contains("The app is closing."), "{error}");
    closing(projects.list_on_host("h").err().unwrap().to_string());
    // "No live session" would let a host be removed under its agents.
    closing(projects.has_live_sessions("h").err().unwrap().to_string());
    let revealing = projects.reveal_projects("h").now_or_never().unwrap();
    closing(revealing.err().unwrap().to_string());
}

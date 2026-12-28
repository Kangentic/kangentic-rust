//! What a project passes on of what all projects share.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_commands::app::{ProjectSettings, RemoteProject};
use kangentic_agent_core::project_context::{ContextApp, ProjectContext};
use kangentic_shared_domain::issue_links::IssueLinkServers;
use serde_json::json;

use super::bench::Log;
use super::world::World;

#[test]
fn a_project_has_its_own_priorities_and_the_users_servers_and_ports() {
    let servers = IssueLinkServers {
        gitlab: vec!["https://gitlab.example.org".to_owned()],
    };
    let of_user = servers.clone();
    let asked_for_ports = Rc::new(Cell::new(0));
    let asked = Rc::clone(&asked_for_ports);
    let app = ContextApp {
        priority_levels: Some(Arc::new(|project_id| {
            Ok(Some(vec![
                "Later".to_owned(),
                format!("Now in {project_id}"),
            ]))
        })),
        issue_link_servers: Rc::new(move || of_user.clone()),
        port_forwards: Rc::new(move || {
            asked.set(asked.get() + 1);
            None
        }),
        ..World::new(&json!({}), Log::default()).app()
    };
    let project = ProjectContext::of(app, "p1").unwrap().unwrap();
    let levels: Vec<_> = project
        .priority_levels()
        .into_iter()
        .map(|level| level.0)
        .collect();
    assert_eq!(levels, ["Later", "Now in p1"]);
    assert_eq!(project.issue_link_servers(), servers);
    assert!(project.port_forwards().is_none());
    assert_eq!(asked_for_ports.get(), 1);
}

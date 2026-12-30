//! The repositories of the global database.

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;

use kangentic_database::DatabaseKind::Global;
use kangentic_database::{DatabaseError, DatabaseKind, OpenFailure, OpenStage};
use kangentic_db_repositories::{
    AgentAccountRepository, DevPortListener, DevPortListeners, DevPortRepository, FailureLog,
    GlobalDatabase, ProjectGroupRepository, ProjectRepository, RepositoryError, SoftAccess,
    SshHostRepository,
};
use kangentic_shared_types::{Number, ProjectCreateInput, ProjectRemote, RateLimitWindow};
use rusqlite::Connection;
use serde_json::json;

use crate::harness::{Asked, World, answer, replay, sure};

/// Listeners that note each change, as the recording's listener does.
pub fn listeners(asked: &Asked) -> DevPortListeners {
    let listeners = DevPortListeners::default();
    let asked = asked.clone();
    listeners.on_change(move || {
        asked.push(json!("ports changed"));
        Ok(())
    });
    listeners
}

#[test]
fn agent_accounts() {
    replay("agent-accounts", Global, |world, method, values| {
        let accounts = AgentAccountRepository::new(&world.connection, &world.stamps);
        let first = || values.text(0);
        match method {
            "list" => answer(accounts.list()),
            "listForAgent" => answer(accounts.list_for_agent(&first())),
            "getById" => answer(accounts.get_by_id(&first())),
            "insert" => answer(accounts.insert(&values.get(0))),
            "updateIdentity" => answer(accounts.update_identity(&first(), &values.get(1))),
            "setFolderPath" => answer(accounts.set_folder_path(&first(), &values.text(1))),
            "clearUsage" => answer(accounts.clear_usage(&first())),
            "updateStatus" => answer(accounts.update_status(&first(), values.get(1))),
            "setRefusal" => {
                let text = values.optional_text(2);
                answer(accounts.set_refusal(&first(), &values.text(1), text.as_deref()))
            }
            "clearRefusal" => answer(accounts.clear_refusal(&first())),
            "pickedFor" => answer(accounts.picked_for(&first())),
            "setPick" => answer(accounts.set_pick(&first(), &values.text(1))),
            "clearPick" => answer(accounts.clear_pick(&first())),
            "clearAllPicks" => answer(accounts.clear_all_picks()),
            "setHistoryPrivate" => answer(accounts.set_history_private(&first(), values.get(1))),
            "updateUsage" => {
                let absent: Option<Vec<String>> = values.get(2);
                let windows: Vec<RateLimitWindow> = values.get(1);
                answer(accounts.update_usage(&first(), &windows, absent.as_deref(), values.get(3)))
            }
            "usageSourceOf" => answer(accounts.usage_source_of(&first())),
            "reorder" => answer(accounts.reorder(&first(), &values.get::<Vec<_>>(1))),
            "delete" => answer(accounts.delete(&first())),
            "hide" => answer(accounts.hide(&first())),
            "reveal" => answer(accounts.reveal(&first())),
            "removedNames" => answer(accounts.removed_names()),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn project_groups() {
    replay("project-groups", Global, |world, method, values| {
        let groups = ProjectGroupRepository::new(&world.connection, &world.stamps);
        match method {
            "list" => answer(groups.list()),
            "create" => answer(groups.create(&values.get(0))),
            "update" => answer(groups.update(&values.text(0), &values.text(1))),
            "delete" => answer(groups.delete(&values.text(0))),
            "reorder" => answer(groups.reorder(&values.get::<Vec<String>>(0))),
            "setCollapsed" => answer(groups.set_collapsed(&values.text(0), values.get(1))),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn projects() {
    replay("projects", Global, |world, method, values| {
        let listeners = listeners(&world.asked);
        let World {
            connection,
            stamps,
            asked,
            ..
        } = world;
        let projects = ProjectRepository::new(connection, stamps, &listeners, asked, asked);
        let (first, second) = (|| values.text(0), || values.optional_text(1));
        match method {
            "list" => answer(projects.list()),
            "listIncludingHidden" => answer(projects.list_including_hidden()),
            "listHidden" => answer(projects.list_hidden()),
            "listOnHost" => answer(projects.list_on_host(&first())),
            "getById" => answer(projects.get_by_id(&first())),
            "getLastOpened" => answer(projects.get_last_opened()),
            "isHidden" => answer(projects.is_hidden(&first())),
            "rememberRegisteredRoots" => {
                projects.remember_registered_roots();
                sure(())
            }
            "create" => answer(projects.create(&values.get(0))),
            "updateLastOpened" => answer(projects.update_last_opened(&first())),
            "delete" => answer(projects.delete(&first())),
            "rename" => answer(projects.rename(&first(), &values.text(1))),
            "updatePath" => answer(projects.update_path(&first(), &values.text(1))),
            "setRemote" => answer(
                projects.set_remote(&first(), values.get::<Option<ProjectRemote>>(1).as_ref()),
            ),
            "setDefaultAgent" => answer(projects.set_default_agent(&first(), &values.text(1))),
            "setDefaultModel" => answer(projects.set_default_model(&first(), second().as_deref())),
            "setDefaultEffort" => {
                answer(projects.set_default_effort(&first(), second().as_deref()))
            }
            "reorder" => answer(projects.reorder(&values.get::<Vec<String>>(0))),
            "setGroup" => answer(projects.set_group(&first(), second().as_deref())),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn ssh_hosts() {
    replay("ssh-hosts", Global, |world, method, values| {
        let listeners = listeners(&world.asked);
        let hosts =
            SshHostRepository::new(&world.connection, &world.stamps, &listeners, &world.asked);
        let first = || values.text(0);
        match method {
            "list" => answer(hosts.list()),
            "listRemoved" => answer(hosts.list_removed()),
            "getById" => answer(hosts.get_by_id(&first())),
            "create" => answer(hosts.create(&values.get(0))),
            "setKey" => {
                answer(hosts.set_key(&first(), values.optional_text(1).as_deref(), values.get(2)))
            }
            "rename" => answer(hosts.rename(&first(), &values.text(1))),
            "setDestination" => answer(hosts.set_destination(&first(), &values.text(1))),
            "markRemoved" => answer(hosts.mark_removed(&first())),
            "restore" => answer(hosts.restore(&first(), &values.text(1))),
            "clearRevealPending" => answer(hosts.clear_reveal_pending(&first())),
            "delete" => answer(hosts.delete(&first())),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn dev_ports() {
    // The listeners of one list of calls, which end with it.
    let current: RefCell<Option<(DevPortListeners, HashMap<String, DevPortListener>)>> =
        RefCell::default();
    replay("dev-ports", Global, |world, method, values| {
        if method == "listAll" && world.connection.total_changes() == 0 {
            current.replace(None);
        }
        let mut current = current.borrow_mut();
        let (listeners, named) =
            current.get_or_insert_with(|| (self::listeners(&world.asked), HashMap::new()));
        let ports =
            DevPortRepository::new(&world.connection, &world.stamps, listeners, &world.asked);
        match method {
            "listAll" => sure(ports.list_all()),
            "listForTask" => sure(ports.list_for_task(&values.text(0))),
            "getByTaskId" => sure(ports.get_by_task_id(&values.text(0))),
            "getByPort" => sure(ports.get_by_port(values.get(0))),
            "claim" => sure(ports.claim(values.get(0), &values.text(1), &values.text(2))),
            "releaseByTaskId" => {
                ports.release_by_task_id(&values.text(0));
                sure(())
            }
            "addFailingListener" => {
                let (name, asked) = (values.text(0), world.asked.clone());
                let listener = listeners.on_change({
                    let name = name.clone();
                    move || {
                        asked.push(json!(name));
                        Err(format!("{name} failed").into())
                    }
                });
                named.insert(name, listener);
                sure(())
            }
            "removeListener" => {
                listeners.remove(named.remove(&values.text(0)).unwrap());
                sure(())
            }
            other => panic!("{other}"),
        }
    });
}

/// The original runs each of these in a transaction, so the list of projects is never left half renumbered or a
/// group half taken away.
#[test]
fn a_write_to_the_list_of_projects_that_fails_halfway_changes_nothing() {
    let world = World::new(Global);
    let listeners = listeners(&world.asked);
    let (connection, stamps, asked) = (&world.connection, &world.stamps, &world.asked);
    let projects = ProjectRepository::new(connection, stamps, &listeners, asked, asked);
    let groups = ProjectGroupRepository::new(connection, stamps);
    let input = |name: &str| -> ProjectCreateInput {
        let input = json!({ "name": name, "path": format!("/work/{name}") });
        serde_json::from_value(input).unwrap()
    };
    let group = groups
        .create(&serde_json::from_value(json!({ "name": "G" })).unwrap())
        .unwrap();
    let first = projects.create(&input("one")).unwrap();
    projects.create(&input("two")).unwrap();
    projects.set_group(&first.id, Some(&group.id)).unwrap();
    let before = json!([projects.list().unwrap(), groups.list().unwrap()]);

    let fail = |at: &str| {
        let trigger =
            format!("CREATE TRIGGER fails BEFORE {at} BEGIN SELECT RAISE(ABORT, 'disk full'); END");
        connection.execute_batch(&trigger).unwrap();
    };
    let still = || {
        connection.execute_batch("DROP TRIGGER fails").unwrap();
        assert_eq!(
            json!([projects.list().unwrap(), groups.list().unwrap()]),
            before
        );
    };

    fail("INSERT ON projects");
    assert!(projects.create(&input("three")).is_err());
    still();
    // The row is gone by then, and the others get their new positions.
    fail("UPDATE ON projects");
    assert!(projects.delete(&first.id).is_err());
    still();
    fail("DELETE ON project_groups");
    assert!(groups.delete(&group.id).is_err());
    still();
}

/// A global database that does not open.
struct Unreachable;

impl GlobalDatabase for Unreachable {
    fn connection(&self) -> Result<&Connection, RepositoryError> {
        Err(OpenFailure {
            database: DatabaseKind::Global,
            stage: OpenStage::Open,
            error: DatabaseError::Sqlite(rusqlite::Error::InvalidQuery),
        }
        .into())
    }
}

/// From `dev-port-ledger-unavailable.test.ts`: a ledger that cannot be reached is an empty one.
#[test]
fn a_database_that_does_not_open_holds_no_ports() {
    let asked = Asked::default();
    let listeners = listeners(&asked);
    let stamps = kangentic_database::SystemStamps;
    let ports = DevPortRepository::new(&Unreachable, &stamps, &listeners, &asked);
    assert!(ports.list_all().is_empty());
    assert!(ports.list_for_task("task-1").is_empty());
    assert_eq!(ports.get_by_task_id("task-1"), None);
    assert_eq!(ports.get_by_port(Number::new(5173.0)), None);
    assert!(!ports.claim(Number::new(5173.0), "p-1", "task-1"));
    ports.release_by_task_id("task-1");
    assert!(
        ProjectGroupRepository::new(&Unreachable, &stamps)
            .list()
            .is_err()
    );
}

/// Keeps how each failed access is to be logged. The recordings have only that it was reported.
#[derive(Default)]
struct Accesses(RefCell<Vec<SoftAccess>>);

impl FailureLog for Accesses {
    fn report(&self, _: &(dyn Error + 'static), _: &'static str) {}

    fn degraded(&self, _: &(dyn Error + 'static), access: SoftAccess) {
        self.0.borrow_mut().push(access);
    }
}

/// The words are those of `project-repository.ts`.
#[test]
fn projects_that_cannot_be_read_do_not_stop_the_start() {
    let (asked, log) = (Asked::default(), Accesses::default());
    let listeners = listeners(&asked);
    let stamps = kangentic_database::SystemStamps;
    ProjectRepository::new(&Unreachable, &stamps, &listeners, &asked, &log)
        .remember_registered_roots();
    assert!(asked.take().is_empty());
    let access = SoftAccess {
        operation: "rememberRegisteredRoots",
        note: "Sentry path redaction starts without the registered project roots.",
        tag: "[db]",
        expected: false,
    };
    assert_eq!(*log.0.borrow(), [access]);
}

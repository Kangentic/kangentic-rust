#![expect(
    clippy::unwrap_used,
    reason = "a recording that does not read as expected fails the test"
)]

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use indexmap::IndexMap;
use kangentic_port_fixtures::Case;
use kangentic_pty_output::process_tag::census::{CensusLiveRoot, label_is_agent, sum_census};
use kangentic_pty_output::process_tag::connections::{
    SocketRow, SocketState, address_from_v6, connections_to_listeners, listening_pids_of,
    pair_local_connections,
};
use kangentic_pty_output::process_tag::directories::{
    is_usable_reap_root, resolve_task_directories,
};
use kangentic_pty_output::process_tag::label::{
    is_file_from, label_process, program_name, script_name, split_windows_command_line,
};
use kangentic_pty_output::process_tag::paths::Files;
use kangentic_pty_output::process_tag::plan::{
    EarlierPass, ProcessTable, ReapPlanInput, ReapTaskScope, connection_query_of,
    is_inside_directory, normalize_directory, plan_reap, protected_pids, safety_protected_pids,
    subtree_of,
};
use kangentic_pty_output::process_tag::probe::{
    has_outside_client, running_in_task_folders, task_tree_of, top_of_running,
};
use kangentic_pty_output::process_tag::scan::{
    LocalConnectionRead, ProcessIdentity, ScannedProcess, seeds_and_descendants,
};
use kangentic_pty_output::process_tag::tag::{
    add_task_process_tag, is_valid_task_tag, list_in_wslenv, parse_wsl_shell_spec,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::each_case;
use crate::processes::{
    PLATFORMS, RecordedFiles, RecordedProcess, ascending, identity, identity_text, pids_of,
    processes,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedPlan {
    processes: Vec<RecordedProcess>,
    tasks: Vec<(String, Value)>,
    main_pid: u32,
    live_root_pids: Vec<u32>,
    #[serde(default)]
    case_insensitive_paths: bool,
    connections: Option<LocalConnectionRead>,
    keep_identities: Option<Vec<String>>,
    kept_outside_identities: Option<Vec<String>>,
    signalled_identities: Option<Vec<String>>,
}

fn scope(recorded: &Value) -> ReapTaskScope {
    ReapTaskScope {
        directories: serde_json::from_value(recorded["directories"].clone()).unwrap(),
        worktree_path: recorded["worktreePath"].as_str().map(str::to_owned),
    }
}

fn sorted(identities: &HashSet<ProcessIdentity>) -> Vec<String> {
    let mut identities: Vec<String> = identities.iter().map(identity_text).collect();
    identities.sort_unstable();
    identities
}

#[test]
fn plans_the_reaps_the_original_plans() {
    each_case("plan-reap", |case| {
        let recorded: RecordedPlan = case.argument(0);
        let processes = processes(recorded.processes);
        let tasks: IndexMap<String, ReapTaskScope> = recorded
            .tasks
            .iter()
            .map(|(task_id, recorded)| (task_id.clone(), scope(recorded)))
            .collect();
        let identities = |texts: &Option<Vec<String>>| {
            texts.iter().flatten().map(|text| identity(text)).collect()
        };
        let earlier = EarlierPass {
            kept: identities(&recorded.keep_identities),
            kept_outside: identities(&recorded.kept_outside_identities),
            signalled: identities(&recorded.signalled_identities),
        };
        let table = ProcessTable {
            processes: &processes,
            main_pid: recorded.main_pid,
            live_root_pids: &recorded.live_root_pids,
        };
        let input = ReapPlanInput {
            table,
            tasks: &tasks,
            case_insensitive_paths: recorded.case_insensitive_paths,
            connections: recorded.connections.as_ref(),
            earlier: Some(&earlier),
        };
        let plan = plan_reap(input);
        let query = connection_query_of(input);
        let roots: Vec<Value> = plan
            .roots
            .iter()
            .map(|root| json!({ "pid": root.process.pid, "taskId": root.task_id }))
            .collect();
        let kept: Vec<Value> = plan
            .kept
            .iter()
            .map(|kept| {
                json!({
                    "pid": kept.process.pid,
                    "taskId": kept.task_id,
                    "reason": kept.reason.as_str(),
                    "because": {
                        "basis": format!("{:?}", kept.because.basis).to_lowercase(),
                        "evidencePid": kept.because.evidence_pid,
                    },
                })
            })
            .collect();
        case.assert_returns(&json!({
            "targets": pids_of(plan.targets),
            "roots": roots,
            "kept": kept,
            "keptIdentities": sorted(&plan.kept_identities),
            "keptOutsideIdentities": sorted(&plan.kept_outside_identities),
            "listeners": pids_of(query.listeners),
            "clients": pids_of(query.clients),
            "protected": ascending(&protected_pids(table)),
            "safetyProtected": ascending(&safety_protected_pids(table)),
        }));
    });
}

#[test]
fn finds_what_is_under_a_process() {
    each_case("subtree-of", |case| {
        let root: RecordedProcess = case.argument(0);
        let processes = processes(case.argument(1));
        case.assert_returns(&pids_of(subtree_of(&root.0, &processes, &case.argument(2))));
    });
    each_case("seeds-and-descendants", |case| {
        let processes = processes(case.argument(0));
        let tag: String = case.argument(1);
        let reached =
            seeds_and_descendants(&processes, |scanned| scanned.tag.as_ref() == Some(&tag));
        case.assert_returns(&pids_of(reached.into_iter().map(|index| &processes[index])));
    });
}

#[test]
fn compares_folders_as_the_original_does() {
    each_case("normalize-directory", |case| {
        let (directory, root): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&json!([
            normalize_directory(&directory, true),
            normalize_directory(&directory, false),
            is_inside_directory(&directory, &root, true),
            is_inside_directory(&directory, &root, false),
        ]));
    });
}

#[test]
fn finds_what_a_paused_task_runs() {
    let task_id = "7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7";
    let scope = ReapTaskScope {
        directories: vec![
            "/home/dev/project".to_owned(),
            "/home/dev/project/.kangentic/worktrees/task-1".to_owned(),
        ],
        worktree_path: Some("/home/dev/project/.kangentic/worktrees/task-1".to_owned()),
    };
    each_case("task-tree-probe", |case| {
        let processes = processes(case.argument(0));
        let protected: HashSet<u32> = case.argument(1);
        let table = ProcessTable {
            processes: &processes,
            main_pid: 1000,
            live_root_pids: &[],
        };
        let case_insensitive_paths = case.argument::<Option<bool>>(3).unwrap_or_default();
        let running =
            running_in_task_folders(table, &protected, task_id, &scope, case_insensitive_paths);
        let tree = task_tree_of(table, &protected, task_id);
        case.assert_returns(&json!({
            "running": pids_of(running.iter().copied()),
            "top": pids_of(top_of_running(&running)),
            "tree": ascending(&tree.pids),
            "listeners": pids_of(tree.query.listeners),
            "clients": pids_of(tree.query.clients),
            "connected": has_outside_client(&case.argument(2), &tree.pids),
        }));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedCensus {
    processes: Vec<RecordedProcess>,
    electron_pids: HashSet<u32>,
    live_roots: Vec<CensusLiveRoot>,
    labels: HashMap<u32, String>,
    agent_process_names: Vec<String>,
}

#[test]
fn adds_up_the_memory_as_the_original_does() {
    each_case("sum-census", |case| {
        let recorded: RecordedCensus = case.argument(0);
        let processes = processes(recorded.processes);
        let census = sum_census(&processes, &recorded.electron_pids, &recorded.live_roots);
        case.assert_returns(&json!({
            "describes": pids_of(census.label_targets()),
            "census": census.named(&recorded.labels, &recorded.agent_process_names),
        }));
    });
    each_case("label-is-agent", |case| {
        let agent_process_names: Vec<String> = case.argument(1);
        case.assert_returns(&label_is_agent(
            &case.argument::<String>(0),
            &agent_process_names,
        ));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedCommand {
    executable_path: Option<String>,
    argv: Vec<String>,
    files: Vec<String>,
}

#[test]
fn names_a_process_as_the_original_does() {
    each_case("label-process", |case| {
        let RecordedCommand {
            executable_path,
            argv,
            files,
        } = case.argument(0);
        let is_file = |argument: &str| files.iter().any(|file| file == argument);
        case.assert_returns(&label_process(executable_path.as_deref(), &argv, is_file));
    });
    each_case("program-name", |case| {
        case.assert_returns(&program_name(&case.argument::<String>(0)));
    });
    each_case("script-name", |case| {
        case.assert_returns(&script_name(&case.argument::<String>(0)));
    });
    each_case("split-windows-command-line", |case| {
        case.assert_returns(&split_windows_command_line(&case.argument::<String>(0)));
    });
}

fn socket_row(recorded: &Value) -> SocketRow {
    let address = |name: &str| recorded[name].as_str().unwrap().parse::<IpAddr>().unwrap();
    let port = |name: &str| u16::try_from(recorded[name].as_u64().unwrap()).unwrap();
    SocketRow {
        state: match recorded["state"].as_str().unwrap() {
            "listen" => SocketState::Listen,
            "established" => SocketState::Established,
            _ => SocketState::Other,
        },
        local_address: address("localAddress"),
        local_port: port("localPort"),
        remote_address: address("remoteAddress"),
        remote_port: port("remotePort"),
        owner_pids: serde_json::from_value(recorded["ownerPids"].clone()).unwrap(),
        inode: None,
    }
}

#[test]
fn pairs_the_connections_the_original_pairs() {
    each_case("local-connections", |case| {
        let rows: Vec<SocketRow> = case
            .argument::<Vec<Value>>(0)
            .iter()
            .map(socket_row)
            .collect();
        let (listeners, clients): (HashSet<u32>, HashSet<u32>) =
            (case.argument(1), case.argument(2));
        let place = |row: &SocketRow| rows.iter().position(|other| std::ptr::eq(other, row));
        let connections: Vec<Value> = connections_to_listeners(&rows, &listeners)
            .iter()
            .map(|connection| {
                json!({
                    "server": place(connection.server),
                    "listenerSide": connection.listener_side,
                    "peer": connection.peer.map(place),
                })
            })
            .collect();
        case.assert_returns(&json!({
            "listening": listening_pids_of(&rows, &listeners),
            "connections": connections,
            "pairs": pair_local_connections(&rows, &listeners, &clients),
        }));
    });
    each_case("ipv6-from-bytes", |case| {
        // The original writes every group of an IPv6 address out.
        let text = match address_from_v6(case.argument(0)) {
            IpAddr::V4(address) => address.to_string(),
            IpAddr::V6(address) => address
                .segments()
                .map(|group| format!("{group:x}"))
                .join(":"),
        };
        case.assert_returns(&text);
    });
}

#[test]
fn reads_and_writes_the_tag_as_the_original_does() {
    each_case("is-valid-task-tag", |case| {
        case.assert_returns(&is_valid_task_tag(&case.argument::<String>(0)));
    });
    each_case("parse-wsl-shell-spec", |case| {
        case.assert_returns(&parse_wsl_shell_spec(&case.argument::<String>(0)));
    });
    each_case("add-task-process-tag", |case| {
        let mut environment: IndexMap<String, String> = case.argument(0);
        let options: Value = case.argument(2);
        add_task_process_tag(
            &mut environment,
            &case.argument::<String>(1),
            options["wslShell"] == true,
            options["inheritedWslEnv"].as_str(),
        );
        case.assert_returns(&environment);
    });
    each_case("list-in-wslenv", |case| {
        let mut environment: IndexMap<String, String> = case.argument(0);
        let names: Vec<String> = case.argument(1);
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let (inherited, flags): (Option<String>, Option<String>) =
            (case.argument(2), case.argument(3));
        list_in_wslenv(
            &mut environment,
            &names,
            inherited.as_deref(),
            flags.as_deref().unwrap_or("u"),
        );
        case.assert_returns(&environment);
    });
}

/// Folders that are all there, and where the links among them lead.
struct Links(HashMap<String, String>);

impl Files for Links {
    fn real_path(&self, path: &str) -> Option<String> {
        Some(self.0.get(path).map_or(path, String::as_str).to_owned())
    }

    fn is_file(&self, _: &str) -> bool {
        false
    }
}

#[test]
fn reads_paths_as_each_platform_does() {
    let text = |case: &Case, index: usize| case.argument::<Option<String>>(index);
    for (name, platform) in PLATFORMS {
        each_case(&format!("is-usable-reap-root-{name}"), |case| {
            let (directory, home): (String, String) = (case.argument(0), case.argument(1));
            case.assert_returns(&is_usable_reap_root(&directory, &home, platform));
        });
        each_case(&format!("is-file-from-{name}"), |case| {
            let candidate: String = case.argument(1);
            let files = RecordedFiles(case.files());
            case.assert_returns(&is_file_from(
                text(case, 0).as_deref(),
                &candidate,
                platform,
                &files,
            ));
        });
        each_case(&format!("resolve-task-directories-{name}"), |case| {
            case.assert_returns(&resolve_task_directories(
                text(case, 0).as_deref(),
                text(case, 1).as_deref(),
                &case.argument::<String>(2),
                platform,
                &RecordedFiles(case.files()),
            ));
        });
        each_case(&format!("resolve-linked-directories-{name}"), |case| {
            case.assert_returns(&resolve_task_directories(
                text(case, 0).as_deref(),
                text(case, 1).as_deref(),
                &case.argument::<String>(2),
                platform,
                &Links(case.argument(3)),
            ));
        });
    }
}

/// A plan with no earlier pass is the same as one after a pass that kept and signalled nothing.
#[test]
fn a_first_pass_needs_no_earlier_one() {
    let table = |processes| ProcessTable {
        processes,
        main_pid: 1,
        live_root_pids: &[],
    };
    let scanned = [ScannedProcess {
        pid: 20,
        parent_pid: 1,
        start_key: "a".to_owned(),
        tag: Some("task".to_owned()),
        working_directory: Some("/work".to_owned()),
        ..ScannedProcess::default()
    }];
    let tasks = IndexMap::from([(
        "task".to_owned(),
        ReapTaskScope {
            directories: vec!["/work".to_owned()],
            worktree_path: None,
        },
    )]);
    let plan = plan_reap(ReapPlanInput {
        table: table(&scanned),
        tasks: &tasks,
        case_insensitive_paths: false,
        connections: None,
        earlier: None,
    });
    assert_eq!(pids_of(plan.targets), [20]);
}

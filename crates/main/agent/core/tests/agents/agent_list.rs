//! The list of agents, with the cases of `agent-list-boot-snapshot.test.ts`, `agent-list-handler.test.ts`,
//! `agent-list-capability-fields.test.ts` and `remote-host-agent-detection.test.ts`.

use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::agent_detector::AgentInfo;
use kangentic_agent_common::agent::cli::agent_probe_store::AgentProbeStore;
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
use kangentic_agent_core::adapter::{AgentAdapter, AgentFacts, Feature, PromptDelivery};
use kangentic_agent_core::agent_list::{
    AgentList, AgentListHooks, AgentListParts, BootSettle, CliPathOverrides, HostProbe, Inventory,
    name_learned_models,
};
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_agent_mcp_http::tools::spawn_override_validation::AgentInventory;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointReporter, ErrorReports, ReportDetails,
};
use kangentic_port_fixtures::load;
use kangentic_remote_hosts::sessions::host_agent_probe::{HostAgentProbe, HostAgentStatus};
use kangentic_shared_types::{
    AgentCapabilities, AgentDetectionInfo, AgentDetectionInfoHostStatus,
    AgentDetectionInfoKangenticMcp, PermissionMode,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;

use super::computer::Computer;
use super::stand_in::{Cli, Discoveries, StandIn, held, models, permission, plain_facts};

/// How long a launch takes to settle here.
const SETTLES_AFTER: Duration = Duration::from_secs(15);

struct Launch(watch::Sender<bool>);

impl BootSettle for Launch {
    fn is_settled(&self) -> bool {
        *self.0.borrow()
    }

    fn when_settled(&self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        let mut settled = self.0.subscribe();
        Box::pin(async move {
            settled
                .wait_for(|is_settled| *is_settled)
                .await
                .expect("a launch");
        })
    }
}

/// Several launches of the app on one computer.
struct Bench {
    agents: Vec<Arc<StandIn>>,
    discoveries: Arc<Discoveries>,
    store: Arc<AgentProbeStore>,
    wsl_runs: Arc<AtomicUsize>,
    distros: Arc<WslDistros>,
    launch: Arc<Launch>,
    list: AgentList,
    changes: Arc<AtomicUsize>,
    _folder: TempDir,
}

const DISTRO_VARIABLES: &str = "__KANGENTIC_ENV_BEGIN__\nHOME=/home/dev\nPATH=/home/dev/.local/bin:/usr/bin\n__KANGENTIC_ENV_END__";
const DISTRO_PATHS: &str =
    "\\\\wsl.localhost\\Ubuntu\\home\\dev\r\n\\\\wsl.localhost\\Ubuntu\\\r\nnat\r\n";

impl Bench {
    fn new(agents: Vec<(AgentFacts, Option<Cli>)>) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let store = AgentProbeStore::new(Arc::new(SystemFiles), Platform::current());
        store.enable(
            &folder
                .path()
                .join("agent-probe-cache.json")
                .to_string_lossy(),
        );
        let discoveries = Arc::new(Discoveries::default());
        let wsl_runs = Arc::new(AtomicUsize::new(0));
        let runs = Arc::clone(&wsl_runs);
        let distros = WslDistros::new(
            Arc::new(move |arguments: Vec<String>, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                let asks_paths = arguments
                    .iter()
                    .any(|argument| argument.contains("wslpath"));
                let stdout = if asks_paths {
                    DISTRO_PATHS
                } else {
                    DISTRO_VARIABLES
                };
                Box::pin(async move {
                    Ok(ExecOutput {
                        stdout: stdout.to_owned(),
                        stderr: String::new(),
                    })
                })
            }),
            Arc::new(SystemClock),
        );
        let agents: Vec<Arc<StandIn>> = agents
            .into_iter()
            .map(|(facts, cli)| StandIn::new(facts, cli, &discoveries))
            .collect();
        let (store, distros) = (Arc::new(store), Arc::new(distros));
        let launch = Arc::new(Launch(watch::Sender::new(true)));
        let list = list_of(&agents, &store, &distros, &launch);
        Self {
            agents,
            discoveries,
            store,
            wsl_runs,
            distros,
            launch,
            list,
            changes: Arc::default(),
            _folder: folder,
        }
    }

    fn named(names: &[&'static str]) -> Self {
        let agents = names
            .iter()
            .map(|name| (plain_facts(name), Some(Cli::default())));
        Self::new(agents.collect())
    }

    fn agent(&self, name: &str) -> &StandIn {
        let agent = self.agents.iter().find(|agent| agent.name() == name);
        agent.expect("a stand-in")
    }

    async fn list(&self) -> Inventory {
        self.list_with(&[]).await
    }

    async fn list_with(&self, paths: &[(&str, &str)]) -> Inventory {
        self.list
            .list(&overrides(paths), false)
            .await
            .expect("a list")
    }

    async fn forced(&self) -> Inventory {
        self.list.list(&overrides(&[]), true).await.expect("a list")
    }

    /// The app starts again. Nothing has started an agent yet, and the launch has not settled.
    fn next_launch(&mut self) {
        self.launch = Arc::new(Launch(watch::Sender::new(false)));
        self.list = list_of(&self.agents, &self.store, &self.distros, &self.launch);
        for agent in &self.agents {
            let mut heard = held(&agent.heard);
            heard.detections.clear();
            heard.sign_ins.clear();
            heard.discoveries.clear();
            held(&agent.now).is_in_use = false;
        }
        self.discoveries.most_at_once.store(0, Ordering::SeqCst);
        self.changes = Arc::default();
        let changes = Arc::clone(&self.changes);
        self.list.set_hooks(AgentListHooks {
            on_changed: Some(Arc::new(move || {
                changes.fetch_add(1, Ordering::SeqCst);
            })),
            failure_reporter: None,
        });
    }

    fn use_agents(&self, names: &[&str]) {
        for name in names {
            held(&self.agent(name).now).is_in_use = true;
        }
    }

    async fn settle(&self) {
        tokio::time::sleep(SETTLES_AFTER).await;
        self.launch.0.send_replace(true);
        // The read that follows runs on the time the discoveries take.
        tokio::time::sleep(Duration::from_secs(10)).await;
    }

    fn cli_reads(&self) -> Vec<usize> {
        self.agents.iter().map(|agent| agent.cli_reads()).collect()
    }

    fn changes(&self) -> usize {
        self.changes.load(Ordering::SeqCst)
    }

    fn most_at_once(&self) -> usize {
        self.discoveries.most_at_once.load(Ordering::SeqCst)
    }
}

fn list_of(
    agents: &[Arc<StandIn>],
    store: &Arc<AgentProbeStore>,
    distros: &Arc<WslDistros>,
    launch: &Arc<Launch>,
) -> AgentList {
    let mut registry = AgentRegistry::default();
    for agent in agents {
        registry.register(agent.clone());
    }
    AgentList::new(AgentListParts {
        registry: Arc::new(registry),
        store: Arc::clone(store),
        distros: Arc::clone(distros),
        clock: Arc::new(SystemClock),
        boot: launch.clone(),
    })
}

fn overrides(paths: &[(&str, &str)]) -> CliPathOverrides {
    let owned = |(agent, path): &(&str, &str)| ((*agent).to_owned(), Some((*path).to_owned()));
    paths.iter().map(owned).collect()
}

fn signed_out(models_now: &[&str]) -> Cli {
    Cli {
        signed_in: Ok(Some(false)),
        capabilities: Ok(models(models_now)),
        ..Cli::default()
    }
}

#[tokio::test(start_paused = true)]
async fn an_agent_nothing_has_started_is_listed_from_the_last_launch() {
    let agents = vec![
        (
            plain_facts("alpha"),
            Some(signed_out(&["fast-1", "deep-2"])),
        ),
        (plain_facts("missing"), None),
    ];
    let mut bench = Bench::new(agents);
    bench.list().await;
    bench.next_launch();
    let list = bench.list().await;

    let shown =
        |entry: &AgentDetectionInfo| (entry.name.clone(), entry.found, entry.version.clone());
    let alpha = ("alpha".to_owned(), true, Some("1.0.0".to_owned()));
    assert_eq!(shown(&list[0]), alpha);
    assert_eq!(shown(&list[1]), ("missing".to_owned(), false, None));
    assert_eq!(list[0].authenticated, Some(Some(false)));
    assert_eq!(list[0].capabilities, Some(models(&["fast-1", "deep-2"])));
    assert_eq!(held(&bench.agent("alpha").heard).detections, [(None, true)]);
    assert_eq!(bench.cli_reads(), [0, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_cli_nobody_uses_is_never_started() {
    let mut bench = Bench::named(&["used-one", "used-two", "idle-one", "idle-two"]);
    bench.list().await;
    bench.next_launch();
    bench.use_agents(&["used-one", "used-two"]);
    bench.list().await;
    // While the launch settles, the store answers for the ones in use too.
    assert_eq!(bench.cli_reads(), [0, 0, 0, 0]);

    bench.settle().await;
    assert_eq!(bench.cli_reads(), [2, 2, 0, 0]);

    bench.list.invalidate();
    bench.list().await;
    assert_eq!(bench.cli_reads()[2..], [0, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_build_that_outlasts_the_launch_has_its_agents_in_use_read() {
    let mut bench = Bench::named(&["alpha", "slow"]);
    // Nothing is kept of the slow one, so its CLI is read.
    let failed = Caught::named("Error", "no models");
    held(&bench.agent("slow").now).cli = Some(Cli {
        capabilities: Err(failed),
        ..Cli::default()
    });
    bench.list().await;
    bench.next_launch();
    bench.use_agents(&["alpha", "slow"]);
    {
        let mut now = held(&bench.agent("slow").now);
        now.cli = Some(Cli::default());
        now.discovery_takes = Duration::from_secs(60);
    }
    let (list, launch) = (bench.list.clone(), Arc::clone(&bench.launch));
    let building = tokio::spawn(async move { list.list(&overrides(&[]), false).await });
    tokio::time::sleep(SETTLES_AFTER).await;
    launch.0.send_replace(true);
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(bench.agent("alpha").cli_reads(), 0);

    building.await.expect("a build").expect("a list");
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(bench.agent("alpha").cli_reads(), 2);
}

#[tokio::test(start_paused = true)]
async fn agents_are_read_a_few_at_a_time() {
    let mut bench = Bench::named(&["one", "two", "three", "four", "five", "six", "seven"]);
    for agent in &bench.agents {
        held(&agent.now).discovery_takes = Duration::from_millis(200);
    }
    let list = bench.forced().await;
    let names: Vec<&str> = list.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        names,
        ["one", "two", "three", "four", "five", "six", "seven"]
    );
    assert_eq!(bench.cli_reads(), [2; 7]);
    assert_eq!(bench.most_at_once(), 4);

    bench.next_launch();
    bench.use_agents(&["one", "two", "three", "four", "five"]);
    bench.list().await;
    bench.settle().await;
    assert_eq!(bench.cli_reads(), [2, 2, 2, 2, 2, 0, 0]);
    assert_eq!(bench.most_at_once(), 2);
}

#[tokio::test(start_paused = true)]
async fn one_cli_never_answers_for_another() {
    let mut bench = Bench::named(&["alpha"]);
    bench.list_with(&[("alpha", "/project-a/alpha")]).await;
    bench.next_launch();
    bench.list_with(&[("alpha", "/project-b/alpha")]).await;
    let heard = held(&bench.agent("alpha").heard);
    assert_eq!(heard.discoveries, [("/project-b/alpha".to_owned(), false)]);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_finds_the_same_stays_quiet() {
    let mut bench = Bench::named(&["alpha"]);
    bench.list().await;
    bench.next_launch();
    bench.use_agents(&["alpha"]);
    let listed = bench.list().await;
    bench.settle().await;
    assert_eq!((bench.cli_reads(), bench.changes()), (vec![2], 0));
    assert_eq!(bench.list().await, listed);
    assert_eq!(bench.cli_reads(), [2]);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_finds_something_else_is_told_and_kept() {
    let mut bench = Bench::named(&["alpha"]);
    bench.list().await;
    bench.next_launch();
    bench.use_agents(&["alpha"]);
    held(&bench.agent("alpha").now).cli = Some(signed_out(&["fast-1", "new-3"]));
    assert_eq!(bench.list().await[0].authenticated, Some(Some(true)));

    bench.settle().await;
    assert_eq!(bench.changes(), 1);
    let list = bench.list().await;
    assert_eq!(list[0].authenticated, Some(Some(false)));
    assert_eq!(list[0].capabilities, Some(models(&["fast-1", "new-3"])));
    assert_eq!(bench.cli_reads(), [2]);
}

#[tokio::test(start_paused = true)]
async fn an_agent_is_read_once_something_starts_it() {
    let mut bench = Bench::named(&["alpha", "later"]);
    bench.list().await;
    bench.next_launch();
    bench.list().await;
    bench.settle().await;
    assert_eq!(bench.cli_reads(), [0, 0]);

    held(&bench.agent("later").now).cli = Some(signed_out(&["fast-1"]));
    bench.use_agents(&["later"]);
    bench.list.agent_now_in_use();
    bench.list.agent_now_in_use();
    tokio::time::sleep(Duration::from_millis(4_900)).await;
    assert_eq!(bench.cli_reads(), [0, 0]);
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!((bench.cli_reads(), bench.changes()), (vec![0, 2], 1));
    assert_eq!(bench.list().await[1].authenticated, Some(Some(false)));
}

#[tokio::test(start_paused = true)]
async fn a_read_that_was_overtaken_changes_nothing() {
    let mut bench = Bench::named(&["alpha"]);
    bench.list().await;
    bench.next_launch();
    bench.use_agents(&["alpha"]);
    {
        let mut now = held(&bench.agent("alpha").now);
        now.cli = Some(signed_out(&["fast-1"]));
        now.discovery_takes = Duration::from_millis(500);
    }
    bench.list().await;
    tokio::time::sleep(SETTLES_AFTER).await;
    bench.launch.0.send_replace(true);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(bench.cli_reads(), [2]);
    bench.list.invalidate();
    tokio::time::sleep(Duration::from_secs(10)).await;

    assert_eq!(bench.changes(), 0);
    assert_eq!(bench.list().await[0].authenticated, Some(Some(false)));
    assert_eq!(bench.cli_reads(), [4]);
}

#[tokio::test(start_paused = true)]
async fn a_forced_read_asks_every_cli_and_distro_again() {
    let mut bench = Bench::named(&["alpha"]);
    bench.next_launch();
    bench.list().await;
    let path = bench.agent("alpha").path();
    let discoveries = |bench: &Bench| held(&bench.agent("alpha").heard).discoveries.clone();
    assert_eq!(discoveries(&bench), [(path.clone(), false)]);

    bench.next_launch();
    let facts = |bench: &Bench| bench.distros.resolve_facts("Ubuntu");
    facts(&bench).await.expect("facts");
    bench.list().await;
    facts(&bench).await.expect("facts");
    assert_eq!(bench.wsl_runs.load(Ordering::SeqCst), 2);

    bench.forced().await;
    facts(&bench).await.expect("facts");
    assert_eq!(bench.wsl_runs.load(Ordering::SeqCst), 4);
    assert_eq!(discoveries(&bench), [(path, true)]);
    let heard = held(&bench.agent("alpha").heard);
    assert_eq!(
        (heard.detections.last(), heard.invalidations),
        (Some(&(None, false)), 1)
    );
}

#[tokio::test(start_paused = true)]
async fn eight_sets_of_cli_paths_are_kept() {
    let ask = async |bench: &Bench, set: usize| {
        bench
            .list_with(&[("alpha", &format!("/opt/set-{set}/alpha"))])
            .await;
    };
    let bench = Bench::named(&["alpha"]);
    for set in 0..=8 {
        ask(&bench, set).await;
    }
    assert_eq!(bench.agent("alpha").detections(), 9);
    for set in 1..=8 {
        ask(&bench, set).await;
    }
    assert_eq!(bench.agent("alpha").detections(), 9);
    ask(&bench, 0).await;
    assert_eq!(bench.agent("alpha").detections(), 10);

    let bench = Bench::named(&["alpha"]);
    for set in (0..=7).chain([0, 8, 0]) {
        ask(&bench, set).await;
    }
    assert_eq!(bench.agent("alpha").detections(), 9);
    // The ninth set took the place of the one nobody had asked for the longest.
    ask(&bench, 1).await;
    assert_eq!(bench.agent("alpha").detections(), 10);
}

#[tokio::test(start_paused = true)]
async fn an_empty_cli_path_is_none_and_the_order_of_agents_does_not_matter() {
    let bench = Bench::named(&["alpha", "beta"]);
    bench.list().await;
    bench.list_with(&[("alpha", "")]).await;
    assert_eq!(bench.agent("alpha").detections(), 1);
    bench.list_with(&[("alpha", "/a"), ("beta", "/b")]).await;
    bench.list_with(&[("beta", "/b"), ("alpha", "/a")]).await;
    assert_eq!(bench.agent("alpha").detections(), 2);
}

#[tokio::test(start_paused = true)]
async fn what_a_cli_cannot_say_is_left_out() {
    let failed = || Caught::named("Error", "it ended");
    let mut no_sign_in = plain_facts("no-sign-in");
    no_sign_in.features = &[Feature::DiscoversCapabilities];
    let nobody_can_tell = Cli {
        signed_in: Ok(None),
        ..Cli::default()
    };
    let fails = Cli {
        signed_in: Err(failed()),
        capabilities: Err(failed()),
        ..Cli::default()
    };
    let only_sign_in_fails = Cli {
        signed_in: Err(failed()),
        ..Cli::default()
    };
    let agents = vec![
        (no_sign_in, Some(Cli::default())),
        (plain_facts("nobody-can-tell"), Some(nobody_can_tell)),
        (plain_facts("fails"), Some(fails)),
        (plain_facts("not-installed"), None),
        (plain_facts("only-sign-in-fails"), Some(only_sign_in_fails)),
    ];
    let mut bench = Bench::new(agents);
    let list = bench.list().await;
    let signed_in: Vec<_> = list.iter().map(|entry| entry.authenticated).collect();
    assert_eq!(signed_in, [None, Some(None), Some(None), None, Some(None)]);
    assert_eq!(list[2].capabilities, None);
    assert_eq!(list[4].capabilities, Some(models(&["fast-1"])));
    assert_eq!(bench.agent("not-installed").cli_reads(), 0);

    // A discovery that failed is asked again at the next launch, and not remembered as "no models".
    bench.next_launch();
    bench.list().await;
    assert_eq!(bench.cli_reads(), [0, 0, 2, 0, 0]);
}

#[tokio::test(start_paused = true)]
async fn a_late_capability_read_drops_the_list_and_tells_the_app_once() {
    let mut bench = Bench::named(&["alpha"]);
    bench.next_launch();
    bench.launch.0.send_replace(true);
    bench.list().await;
    bench.list().await;
    assert_eq!((bench.agent("alpha").detections(), bench.changes()), (1, 0));
    let listeners = held(&bench.agent("alpha").heard).listeners.clone();
    assert_eq!(listeners.len(), 1);
    listeners[0]();
    assert_eq!(bench.changes(), 1);
    bench.list().await;
    assert_eq!(bench.agent("alpha").detections(), 2);
    assert_eq!(held(&bench.agent("alpha").heard).listeners.len(), 1);
}

#[derive(Default)]
struct Reports(Mutex<Vec<(Option<String>, ReportDetails)>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        held(&self.0).push((error.error().name.clone(), details));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

#[tokio::test(start_paused = true)]
async fn a_deferred_read_that_fails_is_reported_and_changes_nothing() {
    let mut bench = Bench::named(&["alpha"]);
    bench.list().await;
    bench.next_launch();
    let reports = Arc::new(Reports::default());
    bench.list.set_hooks(AgentListHooks {
        on_changed: None,
        failure_reporter: Some(Arc::new(ChokepointReporter::new(
            "agent_list",
            reports.clone(),
        ))),
    });
    bench.use_agents(&["alpha"]);
    let listed = bench.list().await;
    held(&bench.agent("alpha").now).detection_fails = Some(Caught::named("TypeError", "a defect"));
    bench.settle().await;

    let sent = std::mem::take(&mut *held(&reports.0));
    assert_eq!(sent.len(), 1);
    let stage = sent[0].1.tags.get("stage").map(String::as_str);
    assert_eq!(
        (sent[0].0.as_deref(), stage),
        (Some("TypeError"), Some("in_use_read"))
    );
    assert_eq!(bench.list().await, listed);
}

#[tokio::test(start_paused = true)]
async fn a_list_that_fails_is_built_again() {
    let bench = Bench::named(&["alpha"]);
    held(&bench.agent("alpha").now).detection_fails = Some(Caught::named("TypeError", "a defect"));
    let failure = bench.list.list(&overrides(&[]), false).await;
    assert_eq!(
        failure.err().map(|error| error.to_string()),
        Some("a defect".to_owned())
    );
    held(&bench.agent("alpha").now).detection_fails = None;
    assert_eq!(bench.list().await.len(), 1);
}

/// The original's reads go on when one of them fails, and keep what they find.
#[tokio::test(start_paused = true)]
async fn a_failed_detection_ends_no_other_read() {
    let mut bench = Bench::named(&["slow", "fails", "later"]);
    held(&bench.agent("slow").now).discovery_takes = Duration::from_secs(2);
    held(&bench.agent("fails").now).detection_fails = Some(Caught::named("TypeError", "a defect"));
    assert!(bench.list.list(&overrides(&[]), false).await.is_err());
    assert_eq!(bench.cli_reads(), [2, 0, 2]);

    held(&bench.agent("fails").now).detection_fails = None;
    bench.next_launch();
    bench.list().await;
    // The store answers for the two that were read.
    assert_eq!(bench.cli_reads(), [0, 2, 0]);
}

#[tokio::test(start_paused = true)]
async fn lists_asked_for_at_once_are_one_build_and_a_forced_one_is_another() {
    let bench = Bench::named(&["alpha"]);
    held(&bench.agent("alpha").now).discovery_takes = Duration::from_secs(1);
    let forced = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        held(&bench.agent("alpha").now).cli = Some(signed_out(&["new-3"]));
        bench.forced().await
    };
    let (first, second, forced) = tokio::join!(bench.list(), bench.list(), forced);
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first[0].authenticated, Some(Some(true)));
    assert_eq!(forced[0].authenticated, Some(Some(false)));
    assert_eq!(bench.cli_reads(), [4]);
    // The one that was overtaken is not what is kept.
    assert_eq!(bench.list().await, forced);
}

#[tokio::test(start_paused = true)]
async fn an_entry_says_where_the_cli_is_and_what_is_wrong_with_its_path() {
    let bench = Bench::named(&["alpha", "beta"]);
    let target = json!({
        "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev", "env": {},
        "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev", "uncRoot": r"\\wsl.localhost\Ubuntu",
    });
    held(&bench.agent("alpha").now).found = AgentInfo {
        cli_target: Some(serde_json::from_value(target.clone()).expect("a place")),
        detection_error: Some("It gave no version.".to_owned()),
        unsupported_target: true,
        ..AgentInfo::default()
    };
    let list = bench.list().await;
    assert_eq!(json!(list[0].cli_target), target);
    assert_eq!(
        list[0].detection_error.as_deref(),
        Some("It gave no version.")
    );
    assert_eq!(
        (list[0].unsupported_target, list[1].unsupported_target),
        (Some(true), None)
    );
    assert_eq!(
        (&list[1].cli_target, &list[1].detection_error),
        (&None, &None)
    );
}

#[tokio::test(start_paused = true)]
async fn an_entry_says_what_the_agent_declares() {
    const PER_SESSION: Option<AgentDetectionInfoKangenticMcp> =
        Some(AgentDetectionInfoKangenticMcp::PerSession);
    let of = |name, change: &dyn Fn(&mut AgentFacts)| {
        let mut facts = plain_facts(name);
        change(&mut facts);
        (facts, None)
    };
    let with_mcp = |name, features: &'static [Feature]| {
        of(name, &|facts| {
            facts.kangentic_mcp = PER_SESSION;
            facts.features = features;
        })
    };
    let bench = Bench::new(vec![
        with_mcp("chosen-id", &[Feature::SupportsCallerSessionId]),
        with_mcp("captured-id", &[Feature::CapturesInteractiveSessionId]),
        with_mcp("created-id", &[Feature::CreatesSessionId]),
        with_mcp("no-session-id", &[]),
        with_mcp(
            "no-tools-on-turn-one",
            &[
                Feature::SupportsCallerSessionId,
                Feature::KangenticMcpMissesFirstTurn,
            ],
        ),
        of("typed-prompt", &|facts| {
            facts.kangentic_mcp = PER_SESSION;
            facts.fresh_prompt_delivery = Some(PromptDelivery::Typed);
            facts.features = &[Feature::SupportsCallerSessionId];
        }),
        of("shared-folder", &|facts| {
            facts.kangentic_mcp = Some(AgentDetectionInfoKangenticMcp::SharedFolder);
            facts.features = &[Feature::SupportsCallerSessionId];
        }),
        of("all-readers", &|facts| {
            facts.features = &[
                Feature::ParsesTranscriptWindow,
                Feature::ReadsQueuedUserMessages,
            ];
        }),
        of("no-queued-reader", &|facts| {
            facts.features = &[
                Feature::ParsesTranscriptWindow,
                Feature::SupportsPlanAutoApproval,
            ];
        }),
    ]);
    let list = bench.list().await;
    let that = |holds: fn(&AgentDetectionInfo) -> Option<bool>| {
        let entries = list.iter().filter(|entry| holds(entry) == Some(true));
        entries.map(|entry| entry.name.as_str()).collect::<Vec<_>>()
    };
    let can_run_workflows = that(|entry| entry.supports_workflow_agent);
    assert_eq!(
        can_run_workflows,
        ["chosen-id", "captured-id", "created-id"]
    );
    assert_eq!(that(|entry| entry.reports_user_messages), ["all-readers"]);
    assert_eq!(
        that(|entry| entry.supports_plan_auto_approval),
        ["no-queued-reader"]
    );
}

#[tokio::test(start_paused = true)]
async fn the_modes_a_cli_names_take_the_place_of_the_adapters() {
    let own = vec![
        permission(PermissionMode::Default, "Ask for approval"),
        permission(PermissionMode::Auto, "Approve for me"),
    ];
    let names_its_modes = Cli {
        capabilities: Ok(AgentCapabilities {
            permissions: Some(own.clone()),
            ..AgentCapabilities::default()
        }),
        ..Cli::default()
    };
    let bench = Bench::new(vec![
        (plain_facts("names-its-modes"), Some(names_its_modes)),
        (plain_facts("names-none"), Some(Cli::default())),
    ]);
    let list = bench.list().await;
    assert_eq!(list[0].permissions, own);
    assert_eq!(
        list[1].permissions,
        [permission(PermissionMode::Default, "Default")]
    );
}

#[test]
fn learned_models_are_named_as_the_original_names_them() {
    let computer = Computer::new();
    for case in load(env!("CARGO_MANIFEST_DIR"), "agent-list-learned-models") {
        let agents: Vec<AgentDetectionInfo> = case.argument(0);
        let learned: Option<IndexMap<String, Vec<String>>> = case.argument(1);
        let named = name_learned_models(&computer.agents, &agents, learned.as_ref());
        case.assert_returns(&named);
    }
}

fn probe_of(
    answer: impl Fn(&str) -> HostAgentProbe + Send + Sync + 'static,
) -> (HostProbe, Arc<AtomicUsize>) {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let probe: HostProbe = Arc::new(move |cli_name| {
        count.fetch_add(1, Ordering::SeqCst);
        let answer = answer(cli_name);
        Box::pin(async move { answer })
    });
    (probe, asked)
}

const fn missing() -> HostAgentProbe {
    HostAgentProbe {
        status: HostAgentStatus::Missing,
        version: None,
        detail: None,
    }
}

fn list_of_real_agents(computer: &Computer) -> AgentList {
    let files = Arc::new(SystemFiles);
    AgentList::new(AgentListParts {
        registry: Arc::new(computer.agents.clone()),
        store: Arc::new(AgentProbeStore::new(files, Platform::current())),
        distros: Arc::new(WslDistros::new(
            Arc::new(|_, _| unreachable!("a test asked a distro")),
            Arc::new(SystemClock),
        )),
        clock: Arc::new(SystemClock),
        boot: Arc::new(Launch(watch::Sender::new(true))),
    })
}

/// Every built-in agent, with all it declares. No CLI of this computer is looked for: starting one fails the test.
#[tokio::test]
async fn the_agents_of_a_host_are_listed_as_the_original_lists_them() {
    let computer = Computer::new();
    for case in load(env!("CARGO_MANIFEST_DIR"), "agent-list-host") {
        let probes: IndexMap<String, Value> = case.argument(0);
        let (probe, _) = probe_of(move |cli_name| {
            probes.get(cli_name).map_or_else(missing, |answer| {
                let text = |key: &str| answer[key].as_str().map(str::to_owned);
                HostAgentProbe {
                    status: match answer["status"].as_str() {
                        Some("found") => HostAgentStatus::Found,
                        Some("unknown") => HostAgentStatus::Unknown,
                        _ => HostAgentStatus::Missing,
                    },
                    version: text("version"),
                    detail: text("detail"),
                }
            })
        });
        let list = list_of_real_agents(&computer);
        let list = list
            .list_on_host("host-a", probe, false)
            .await
            .expect("a list");
        let mut shown: Vec<Value> = list.iter().map(|entry| json!(entry)).collect();
        for entry in &mut shown {
            if entry["name"] == "kimi" {
                // The app's own program does what the original found no Node.js for when it was recorded.
                assert_eq!(entry["kangenticMcp"], "per-session");
                entry["kangenticMcp"] = json!("shared-folder");
            }
            entry.as_object_mut().expect("an entry").sort_keys();
        }
        case.assert_returns(&shown);
    }
}

#[tokio::test]
async fn a_host_is_asked_again_only_when_it_has_to_be() {
    let computer = Computer::new();
    let list = list_of_real_agents(&computer);
    let (probe, asked) = probe_of(|_| missing());
    let asked = || asked.load(Ordering::SeqCst);
    let ask = async |host: &str, force: bool| {
        list.list_on_host(host, probe.clone(), force)
            .await
            .expect("a list")
    };
    ask("host-a", false).await;
    let once = asked();
    assert!(once > 0);
    ask("host-a", false).await;
    assert_eq!(asked(), once);
    list.invalidate_host("host-a");
    ask("host-a", false).await;
    assert_eq!(asked(), once * 2);
    ask("host-a", true).await;
    assert_eq!(asked(), once * 3);
    ask("host-b", false).await;
    assert_eq!(asked(), once * 4);

    let (cannot_say, asked) = probe_of(|_| HostAgentProbe {
        status: HostAgentStatus::Unknown,
        detail: Some("Connection timed out".to_owned()),
        ..missing()
    });
    for times in 1..=2 {
        let answer = list.list_on_host("host-c", cannot_say.clone(), false).await;
        let first = &answer.expect("a list")[0];
        assert_eq!(
            first.host_status,
            Some(AgentDetectionInfoHostStatus::Unknown)
        );
        assert_eq!(
            first.detection_error.as_deref(),
            Some("Connection timed out")
        );
        assert_eq!(asked.load(Ordering::SeqCst), once * times);
    }
}

// runs-here: stand-ins answer for every agent.
#[tokio::test(start_paused = true)]
async fn a_tool_that_starts_an_agent_sees_the_agents_that_the_board_sees() {
    let bench = Bench::new(vec![
        (
            plain_facts("alpha"),
            Some(signed_out(&["fast-1", "deep-2"])),
        ),
        (plain_facts("missing"), None),
    ]);

    let listed = bench.list().await;
    let asked = AgentInventory::list(&bench.list, &CliPathOverrides::new()).await;

    assert_eq!(AgentInventory::names(&bench.list), ["alpha", "missing"]);
    assert_eq!(asked.expect("a list"), listed.to_vec());

    // A second read listens to an agent no second time, or each late answer would be told twice.
    bench.forced().await;
    assert_eq!(held(&bench.agent("alpha").heard).listeners.len(), 1);
}

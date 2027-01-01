//! The app's own logs, crashes, load and worktrees.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use jiff::tz::TimeZone;
use kangentic_agent_common::clock::Clock;

use kangentic_agent_common::platform::Platform;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::tools::diagnostics_tools::{self, BaseRefs, Diagnostics, RunningApp};
use kangentic_agent_mcp_http::{ToolError, Toolbox};
use kangentic_git_worktrees::state::worktree_list::WorktreeBaseRefInput;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_types::{ProcessMetrics, ProjectWorktrees, ValueLocation};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::memory::MemoryFiles;
use crate::world::{Agent, FakeApp, OWN, World};

struct Fixed;

impl Clock for Fixed {
    fn now_ms(&self) -> i64 {
        let now: jiff::Timestamp = "2026-03-04T23:59:59.999Z".parse().unwrap();
        now.as_millisecond()
    }
}

struct Running(FakeApp);

fn metrics() -> ProcessMetrics {
    let reading = Value::Null;
    serde_json::from_value(json!({
        "ts": "2026-03-04T10:00:00.000Z", "uptimeSec": 5, "platform": "win32", "arch": "x64",
        "versions": { "kangentic": "0.74.0", "electron": "", "node": "", "chrome": "" },
        "main": {
            "rssBytes": 1, "heapTotalBytes": 1, "heapUsedBytes": 1, "externalBytes": 1, "arrayBuffersBytes": 1,
            "descriptorTable": { "now": reading, "latest": reading, "peak": reading, "kinds": null },
        },
        "processes": [],
    }))
    .unwrap()
}

impl RunningApp for Running {
    fn process_metrics(&self) -> ProcessMetrics {
        metrics()
    }

    /// As the original answers when the projects' folders are gone.
    fn worktrees(
        &self,
        project_id: Option<&str>,
        _: BaseRefs,
    ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
        let mut projects = self.0.all_projects();
        projects.retain(|project| project_id.is_none_or(|id| project.id == id));
        let worktrees = projects.into_iter().map(|project| {
            let remote = project.remote.as_ref().and_then(Option::as_ref);
            let paths = AgentPaths::for_project(&project.path, remote, Platform::Linux);
            ProjectWorktrees {
                location: paths.location(),
                shell_folder: (paths.location() == ValueLocation::Host)
                    .then_some(paths.shell_folder),
                project_path: paths.project_folder,
                project_id: project.id,
                project_name: project.name,
                worktrees: Vec::new(),
                error: None,
            }
        });
        let worktrees = worktrees.collect();
        async { Ok(worktrees) }.boxed()
    }
}

/// What the tools read, on the disk of a case.
pub fn diagnostics(world: &World, case: Option<(&Case, Platform, TimeZone)>) -> Arc<Diagnostics> {
    let (files, platform, time_zone) = match case {
        Some((case, platform, zone)) => (case.files().clone(), platform, zone),
        None => (BTreeMap::new(), Platform::Linux, TimeZone::UTC),
    };
    Arc::new(Diagnostics {
        files: Arc::new(MemoryFiles::new(&files)),
        clock: Arc::new(Fixed),
        app: Arc::new(Running(world.app.clone())),
        config_folder: "/config".to_owned(),
        platform,
        time_zone,
    })
}

fn give(agent: &Agent, world: World, diagnostics: Arc<Diagnostics>) {
    agent.give(move || {
        let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        diagnostics_tools::register(&mut tools, &world.resolver, &diagnostics);
        tools.finish().unwrap()
    });
}

#[tokio::test]
async fn reads_what_the_app_wrote_about_itself() {
    let agent = Agent::start().await;
    let recordings = [
        ("diagnostics", Platform::Linux, TimeZone::UTC),
        (
            "diagnostics-windows",
            Platform::Windows,
            TimeZone::get("America/New_York").unwrap(),
        ),
    ];
    for (recording, platform, zone) in recordings {
        for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
            let world = World::new(case.argument(2));
            let log = world.log.clone();
            let diagnostics = diagnostics(&world, Some((&case, platform, zone.clone())));
            give(&agent, world, diagnostics);
            let name: String = case.argument(0);
            let result = agent.call(&name, &case.argument(1)).await;
            let mut reports = log.take();
            reports.retain(|entry| entry.get("reporter").is_some());
            case.assert_returns(&json!({ "result": result, "reports": reports }));
        }
    }
}

/// The original asks Electron for these, which no recording can.
#[tokio::test]
async fn says_that_the_load_is_of_this_computer() {
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    let read = diagnostics(&world, None);
    give(&agent, world, read);
    let answer = agent
        .call("kangentic_get_process_metrics", &json!({}))
        .await;
    let names: Vec<_> = answer["structuredContent"]
        .as_object()
        .unwrap()
        .keys()
        .collect();
    assert_eq!(names[..2], ["location", "ts"]);
    let mut expected = json!(metrics());
    expected["location"] = json!("local");
    assert_eq!(answer["structuredContent"], expected);
    let text = answer["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("{\n  \"location\": \"local\",\n  \"ts\": "),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), expected);
}

/// A worktree is told against the branch its task started from.
#[tokio::test]
async fn hands_on_how_a_base_branch_is_found() {
    struct Asks;

    impl RunningApp for Asks {
        fn process_metrics(&self) -> ProcessMetrics {
            metrics()
        }

        fn worktrees(
            &self,
            project_id: Option<&str>,
            base_refs: BaseRefs,
        ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
            let base_ref = base_refs(&WorktreeBaseRefInput {
                project_id: project_id.unwrap().to_owned(),
                project_path: "/x".to_owned(),
                worktree_path: "/x".to_owned(),
                branch: None,
                is_main_checkout: false,
            });
            async move { Err(ToolError::new(&base_ref.unwrap())) }.boxed()
        }
    }

    let agent = Agent::start().await;
    let world = World::new(json!({ "baseBranch": "develop" }));
    let read = Diagnostics {
        app: Arc::new(Asks),
        ..Arc::into_inner(diagnostics(&world, None)).unwrap()
    };
    give(&agent, world, Arc::new(read));
    let answer = agent
        .call("kangentic_list_worktrees", &json!({ "project": OWN }))
        .await;
    assert_eq!(answer["content"][0]["text"], "develop");
}

/// The original prints what `enumerateWorktrees` gives as it is, both as text and as `items`.
#[tokio::test]
async fn lists_a_worktree_with_all_that_is_known_of_it() {
    struct Lists(Value);

    impl RunningApp for Lists {
        fn process_metrics(&self) -> ProcessMetrics {
            metrics()
        }

        fn worktrees(
            &self,
            _: Option<&str>,
            _: BaseRefs,
        ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
            let projects = serde_json::from_value(self.0.clone()).unwrap();
            async move { Ok(projects) }.boxed()
        }
    }

    let projects = json!([{
        "projectId": "p", "projectName": "P", "projectPath": "/srv/p", "location": "host", "shellFolder": "/shell/p",
        "worktrees": [{
            "path": "/srv/p/.kangentic/worktrees/1", "location": "host", "localPath": "/shell/p/.kangentic/worktrees/1",
            "branch": null, "baseRef": "main", "dirty": true, "commitsAhead": 2, "commitsBehind": null,
            "lastCommitTs": "2026-03-04T10:00:00.000Z", "isMainCheckout": false,
        }],
    }]);
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    let read = Diagnostics {
        app: Arc::new(Lists(projects.clone())),
        ..Arc::into_inner(diagnostics(&world, None)).unwrap()
    };
    give(&agent, world, Arc::new(read));
    let answer = agent.call("kangentic_list_worktrees", &json!({})).await;
    let text = serde_json::to_string_pretty(&projects).unwrap();
    assert_eq!(answer["content"][0]["text"], text);
    assert_eq!(answer["structuredContent"], json!({ "items": projects }));
}

/// A log takes long to read here: the first look at the clock, which finds today's file, waits for the other
/// tool.
struct SlowDay {
    begins: Mutex<Option<oneshot::Sender<()>>>,
    goes_on: Mutex<Receiver<()>>,
    was_let_go: AtomicBool,
}

impl Clock for SlowDay {
    fn now_ms(&self) -> i64 {
        let begins = self.begins.lock().unwrap().take();
        if let Some(begins) = begins {
            begins.send(()).unwrap();
            let waited = self.goes_on.lock().unwrap();
            let is_let_go = waited.recv_timeout(Duration::from_secs(20)).is_ok();
            self.was_let_go.store(is_let_go, Ordering::Relaxed);
        }
        Fixed.now_ms()
    }
}

/// Lets the slow read go on.
struct LetsGo(Sender<()>);

impl RunningApp for LetsGo {
    fn process_metrics(&self) -> ProcessMetrics {
        self.0.send(()).unwrap();
        metrics()
    }

    fn worktrees(
        &self,
        _: Option<&str>,
        _: BaseRefs,
    ) -> BoxFuture<'static, Result<Vec<ProjectWorktrees>, ToolError>> {
        unreachable!("nobody asks for the worktrees")
    }
}

/// The runtime has one thread, so the second tool is answered only if the read is on another.
#[tokio::test]
async fn a_large_log_is_read_beside_everything_else() {
    let agent = Agent::start().await;
    let world = World::new(json!({}));
    let ((begins, has_begun), (go_on, goes_on)) = (oneshot::channel(), channel());
    let clock = Arc::new(SlowDay {
        begins: Mutex::new(Some(begins)),
        goes_on: Mutex::new(goes_on),
        was_let_go: AtomicBool::new(false),
    });
    let read = Diagnostics {
        app: Arc::new(LetsGo(go_on)),
        clock: Arc::<SlowDay>::clone(&clock),
        ..Arc::into_inner(diagnostics(&world, None)).unwrap()
    };
    give(&agent, world, Arc::new(read));
    let nothing = json!({});
    let other = async {
        has_begun.await.unwrap();
        agent.call("kangentic_get_process_metrics", &nothing).await
    };
    let (log, _) = tokio::join!(agent.call("kangentic_tail_logs", &nothing), other);
    assert_eq!(log.get("isError"), None, "{log}");
    assert!(clock.was_let_go.load(Ordering::Relaxed));
}

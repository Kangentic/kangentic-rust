//! Which route answers a request, and what it needs before it runs.

use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_diagnostics::memory::host_memory_census::HostMemoryCensusTaker;
use serde_json::{Value, json};
use tokio::time::Instant;

use super::app::{InspectedApp, InspectedSessions, MainWindow};
use super::ask::{Answer, Ask, RequestBody};
use super::logs::Logs;
use super::page::{self, evaluate};
use super::terminal::FrameRows;
use super::{ask, input};
use crate::artifact_picture::respond_artifact_picture;
use crate::blocking;
use crate::cookie_jars::CookieJars;
use crate::lag::host::LagJournalHost;
use crate::lag::stall_profiler::StallProfiler;
use crate::reply::Reply;
use crate::scroll_latency::{HostDiagnostics, ProcessorTimes, ScrollLatencyParts};
use crate::workflow_launch::respond_workflow_agent_launch;

const NOT_ATTACHED: &str = "Chrome DevTools Protocol is not currently attached to the main window. Close DevTools (if open) and toggle Settings -> Developer -> Preview Inspection Server off and on to re-attach.";

/// How long a question about the page waits for the page of the last save. The client of the tools gives up after 5 s.
const WAITS_FOR_PAGE: Duration = Duration::from_millis(3500);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// Says why the page is not the one of the last save yet. `None` when it is.
pub type PageBehind = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// What the server is built from.
#[derive(Clone)]
pub struct InspectionParts {
    pub cookie_jars: CookieJars,
    /// The monitor of the app's main thread.
    pub monitor: Arc<LagMonitor>,
    pub stall_profiler: Arc<StallProfiler>,
    pub journal: Arc<LagJournalHost>,
    /// `None` while the app has none.
    pub census: Option<Arc<HostMemoryCensusTaker>>,
    pub processor_times: Arc<dyn ProcessorTimes>,
    pub frame_rows: FrameRows,
    pub files: Arc<dyn Files>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// See [`crate::lag::stall_profiler::stall_profile_directory`].
    pub profile_directory: String,
    pub page_behind: PageBehind,
}

/// Whether a request ends the app.
pub(super) fn is_quit(method: &str, target: &str) -> bool {
    Ask::new(method, target).is_ok_and(|ask| ask.route == "POST /quit")
}

/// Answers the requests of one start of the server.
pub struct Inspector {
    pub(super) app: Arc<dyn InspectedApp>,
    pub(super) parts: InspectionParts,
    /// The port the server is on.
    port: u16,
}

impl Inspector {
    #[must_use]
    pub fn new(app: Arc<dyn InspectedApp>, parts: InspectionParts, port: u16) -> Self {
        Self { app, parts, port }
    }

    /// `handleRequest(request, response)`. `target` is the path and the query.
    ///
    /// `POST /quit` is only answered here. The server ends the app once the answer is out, see [`is_quit`].
    pub async fn answer(&self, method: &str, target: &str, body: impl Into<RequestBody>) -> Reply {
        match Ask::new(method, target) {
            Ok(ask) => self
                .dispatch(&ask, body.into())
                .await
                .unwrap_or_else(|refusal| refusal),
            Err(error) => error.into(),
        }
    }

    async fn dispatch(&self, ask: &Ask, body: RequestBody) -> Answer {
        match ask.route.as_str() {
            "GET /info" => return Ok(self.info()),
            "GET /process-metrics" => return Ok(Reply::ok(&self.app.process_metrics())),
            "GET /event-loop-lag" => {
                return match ask.text("launch") {
                    Some(launch) => self.lag_journal(launch, ask).await,
                    None => self.event_loop_lag().await,
                };
            }
            "GET /pty-pipeline" => return self.pty_pipeline().await,
            "GET /memory-census" => return self.memory_census().await,
            "GET /terminal-state" => return self.terminal_state().await,
            "GET /terminal-forensics" => return self.terminal_forensics(ask).await,
            "GET /logs" | "GET /crashes" | "GET /ipc-log" => return self.logs(ask).await,
            "GET /engine-state" => return self.engine_state(ask),
            "GET /renderer-state" => {
                self.newest_page().await?;
                return self.renderer_state().await;
            }
            "GET /store-state" => {
                self.newest_page().await?;
                return self.store_state(ask).await;
            }
            "GET /console" => return self.console(ask),
            "POST /cookie-jar-list" | "POST /cookie-jar-copy" => {
                self.require_unsafe("Settings → Developer → Allow Unsafe Operations is off (gates the cookie-jar rig; cookie values are credentials).")?;
                let body = body.json().await?;
                let jars = &self.parts.cookie_jars;
                return Ok(match ask.route.ends_with("list") {
                    true => jars.list(&body).await,
                    false => jars.copy(&body).await,
                });
            }
            "POST /workflow-agent-launch" => {
                self.require_unsafe("Settings → Developer → Allow Unsafe Operations is off (gates the workflow agent launch; it carries the MCP token).")?;
                let (body, context) = (body.json().await?, self.app.context());
                let launch = blocking(move || {
                    let app = context
                        .as_ref()
                        .map(|context| (&context.data, &*context.workflow_start));
                    respond_workflow_agent_launch(&body, app)
                });
                return Ok(launch.await?);
            }
            "POST /artifact-picture" => {
                self.require_unsafe("Settings → Developer → Allow Unsafe Operations is off (gates the artifact picture; it reads any project).")?;
                let body = body.json().await?;
                let app = self
                    .app
                    .context()
                    .map(|context| (context.data, context.artifacts));
                return respond_artifact_picture(&body, app).await;
            }
            "POST /quit" => return Ok(Reply::ok(&json!({ "ok": true }))),
            "POST /cpu-profile" => return self.cpu_profile(body).await,
            "POST /block-main" => {
                self.require_unsafe("Settings → Developer → Allow Unsafe Operations is off (gates /block-main; it freezes the main process).")?;
                return self.block_main(body).await;
            }
            _ => {}
        }

        self.newest_page().await?;
        let window = self.window()?;
        if !window.page.is_attached() {
            return Err(Reply::error(503, "cdp-not-attached", NOT_ATTACHED));
        }
        let page = &window.page;
        match ask.route.as_str() {
            "GET /screenshot" => page::screenshot(&window, ask).await,
            "POST /scroll-latency" => {
                let sessions = self.sessions("Session manager is not available.")?;
                let parts = ScrollLatencyParts {
                    host: sessions as Arc<dyn HostDiagnostics>,
                    processor_times: Arc::clone(&self.parts.processor_times),
                    clock: Arc::clone(&self.parts.clock),
                    files: Arc::clone(&self.parts.files),
                    platform: self.parts.platform,
                    profile_directory: self.parts.profile_directory.clone(),
                };
                // A body that does not read is the same as none here.
                let body = body.read().await.unwrap_or_default();
                Ok(parts.respond(&body, page).await?)
            }
            "GET /screenshot-element" => page::screenshot_element(&window, ask).await,
            "GET /dom" => page::dom(page, ask).await,
            "GET /computed-style" => page::computed_style(page, ask).await,
            "GET /bounding-box" => page::bounding_box(page, ask).await,
            "GET /query-all" => page::query_all(page, ask).await,
            "GET /bounding-box-all" => page::bounding_box_all(page, ask).await,
            "GET /accessibility-tree" => page::accessibility_tree(page).await,
            "GET /react-component" => page::react_component(page, ask).await,
            "GET /react-tree" => page::react_tree(page, ask).await,
            "GET /react-recent-renders" => page::react_recent_renders(page, ask).await,
            "GET /mutations" => page::mutations(page, ask).await,
            _ if ask.is_post => self.post(&window, ask, &body.json().await?).await,
            route => Err(Reply::error(404, "unknown-route", route)),
        }
    }

    /// Without an original, whose page is never behind for long. Whoever has just saved a change must not take the page from
    /// before it for the new one.
    async fn newest_page(&self) -> Result<(), Reply> {
        let end = Instant::now() + WAITS_FOR_PAGE;
        while let Some(why) = (self.parts.page_behind)() {
            if Instant::now() >= end {
                return Err(Reply::error(503, "page-not-there-yet", &why));
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        }
        Ok(())
    }

    /// `handlePostRequest(route, options, window, request, response)`
    async fn post(&self, window: &MainWindow, ask: &Ask, body: &Value) -> Answer {
        let page = &window.page;
        match ask.route.as_str() {
            "POST /click" => self.click(page, body).await,
            "POST /type" => input::type_text(page, body).await,
            "POST /keypress" => input::press_keys(page, body).await,
            "POST /drag" => input::drag(page, body).await,
            "POST /drop-files" => self.drop_files(page, body).await,
            "POST /wait" => self.wait(page, body).await,
            "POST /script" => self.script(window, body).await,
            "POST /command" => self.command(body).await,
            "POST /pty-input" => self.pty_input(body),
            "POST /eval" => {
                self.require_unsafe("Settings → Developer → Allow Unsafe Operations is off (gates kangentic_devtools_eval; the Kangentic browser has its own Allow eval under Browser automation).")?;
                let Some(expression) = ask::string(body, "expression") else {
                    let detail = "`expression` is required.";
                    return Err(Reply::error(400, "missing-expression", detail));
                };
                let value = evaluate(page, expression).await?;
                Ok(Reply::ok(&json!({ "value": value })))
            }
            "POST /inject-session-event" => {
                self.require_unsafe(
                    "Settings → Developer → Allow Unsafe Operations is off (gates session-event injection).",
                )?;
                self.inject_session_event(body)
            }
            "POST /capture-trace" => self.capture_trace(body).await,
            route => Err(Reply::error(404, "unknown-route", route)),
        }
    }

    /// `buildInfo(options)`
    fn info(&self) -> Reply {
        let sessions = self.app.sessions();
        let session_ids = sessions.map(|sessions| sessions.session_ids());
        Reply::ok(&json!({
            "pid": std::process::id(),
            "port": self.port,
            "sessionIds": session_ids.unwrap_or_default(),
            "ts": self.now(),
            "evalEnabled": self.app.allows_unsafe_operations(),
            "mainWindowAttached": self.app.main_window().is_some(),
            "kangenticVersion": self.app.version(),
            "worktreePath": self.app.project_root(),
        }))
    }

    async fn logs(&self, ask: &Ask) -> Answer {
        let Some(root) = self.app.project_root().filter(|root| !root.is_empty()) else {
            return Ok(Reply::ok(&json!([])));
        };
        let (files, platform, now) = (
            Arc::clone(&self.parts.files),
            self.parts.platform,
            self.now(),
        );
        let ask = ask.clone();
        blocking(move || {
            let logs = Logs {
                files: &*files,
                platform,
                root: &root,
                today: now.get(..10).unwrap_or_default(),
            };
            match ask.route.as_str() {
                "GET /logs" => logs.log(&ask),
                "GET /crashes" => logs.crashes(&ask),
                _ => logs.ipc_log(&ask),
            }
        })
        .await
    }

    pub(super) fn window(&self) -> Result<MainWindow, Reply> {
        let missing = || Reply::error(503, "no-main-window", "Main window is not available yet.");
        self.app.main_window().ok_or_else(missing)
    }

    /// `detail` differs in the original from one route to another.
    pub(super) fn sessions(&self, detail: &str) -> Result<Arc<dyn InspectedSessions>, Reply> {
        let missing = || Reply::error(503, "no-session-manager", detail);
        self.app.sessions().ok_or_else(missing)
    }

    pub(super) fn require_unsafe(&self, detail: &str) -> Result<(), Reply> {
        match self.app.allows_unsafe_operations() {
            true => Ok(()),
            false => Err(Reply::error(403, "eval-disabled", detail)),
        }
    }
}

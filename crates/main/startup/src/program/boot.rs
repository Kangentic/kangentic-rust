//! What the app does before it is ready, and its start (the top level and `whenReady` of `index.ts`).

use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::client::{HEARTBEAT_INTERVAL_MS, sanitize_error_message};
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::run_uptime::RUN_UPTIME_CHECKPOINT_INTERVAL_MS;
use kangentic_analytics::analytics::umami::{PropValue, UmamiProps};
use serde_json::json;
use tokio::sync::oneshot;

use super::app::{Step, ToolServerAddress, WindowStep, Work};
use super::{Program, UncaughtSource, resolve_graphics_mode};
use crate::quit::clean_up::StepError;

/// The folders that removed worktrees left in the settings of the agents are swept this long after the start.
const ADAPTER_FOLDER_SWEEP_DELAY: Duration = Duration::from_millis(60_000);
/// How long the start waits for the search for old processes of a build for developers.
const REAP_CAP: Duration = Duration::from_millis(2000);

/// Whether the program goes on after [`Program::prepare`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Prepared {
    GoOn,
    /// The app already runs with this data folder. [`exit_app`](super::ProgramApp::exit_app) was called, and that app
    /// shows its window.
    RunsAlready,
}

fn interval(milliseconds: i64) -> Duration {
    Duration::from_millis(milliseconds.unsigned_abs())
}

impl Program {
    /// Everything before the window library is ready: the top level of `index.ts`.
    ///
    /// # Errors
    /// When a part fails that the app cannot do without. The original ends there too.
    pub fn prepare(&self) -> Result<Prepared, StepError> {
        let (app, facts) = (&self.app, &self.facts);
        self.startup_timer.mark("process_start");
        if facts.is_dev {
            self.run(Step::StartEventLoopLagMonitor)?;
        }
        self.run(Step::DropInheritedAccountHomes)?;
        self.run(Step::InstallMessageReporting)?;
        self.run(Step::InstallDiagnostics)?;
        if facts.is_dev {
            self.run(Step::InstallDevtools)?;
        }
        self.run(Step::InitAnalytics)?;
        let previous_run = app.peek_previous_run();
        app.init_error_reporting(previous_run.as_ref());
        if let Some(folder) = &facts.launch.browser_data_folder {
            app.set_browser_data_folder(folder);
        }
        let graphics = resolve_graphics_mode(
            facts.is_test,
            &app.settings(),
            || app.pending_gpu_escalation(),
            previous_run.as_ref(),
        );
        self.graphics.set(graphics);
        if graphics.software {
            self.run(Step::DisableGraphicsCard)?;
            app.append_switch("in-process-gpu");
            tracing::warn!("[GPU-HEALTH] Starting without graphics acceleration.");
        }
        if graphics.engaged_now {
            self.gpu_notice_waits.set(true);
        }
        app.append_switch("force-prefers-no-reduced-motion");
        self.run(Step::SetAppId)?;
        if !facts.launch.is_ephemeral && !facts.is_test && !app.request_single_instance_lock() {
            app.exit_app();
            return Ok(Prepared::RunsAlready);
        }
        self.run(Step::SkipConsoleListHelper)?;
        self.run(Step::SetApplicationMenu)?;
        Ok(Prepared::GoOn)
    }

    /// The window library is ready. A failure is counted and logged, and the app stays, with a window or without.
    #[must_use]
    pub fn start(&self) -> LocalBoxFuture<'static, ()> {
        let program = self.this();
        Box::pin(async move {
            if let Err(error) = program.boot().await {
                program
                    .uncaught
                    .report(UncaughtSource::Startup, &*error, false);
                program.gate.mark_complete();
            }
        })
    }

    async fn boot(&self) -> Result<(), StepError> {
        let (app, facts) = (&self.app, &self.facts);
        self.startup_timer.mark("app_ready");
        if let Err(error) = self.run(Step::InitLanguage) {
            tracing::error!(
                "[I18N] Failed to load the display language; staying in English: {error}"
            );
        }
        self.run(Step::AttachCheckpointDriver)?;
        self.run(Step::SetWorktreeRemovedListener)?;
        let program = self.this.clone();
        self.timers.after(ADAPTER_FOLDER_SWEEP_DELAY, move || {
            if let Some(program) = program.upgrade() {
                program.begin_unwatched(Work::SweepRemovedFolderTrust);
            }
        });
        self.run(Step::SetWorktreeRemovingListener)?;
        self.run(Step::SetAppId)?;
        self.take_shell_env().await;
        self.run(Step::SetDatabaseOpenFailureNotifier)?;
        self.run(Step::SetGlobalDatabaseFailureNotifier)?;
        self.run(Step::SetWriteFailureNotifier)?;

        self.startup_timer.phase("ensureGlobalDbReadable");
        let global_database = app.ensure_global_database_readable().await;
        self.startup_timer.end_phase("ensureGlobalDbReadable");
        if let Err(error) = global_database {
            let message = sanitize_error_message(&error.to_string());
            self.track_app_error("globalDbUnreadable", &message);
            app.exit_app();
            return Ok(());
        }
        self.run(Step::RememberRegisteredRoots)?;
        self.run(Step::EnsureSpawnHelperPermissions)?;
        if !facts.settings_file_existed {
            self.save_settings([("lastWhatsNewShownVersion", json!(facts.version))]);
        }
        self.run(Step::ConfigureArtifactServer)?;
        self.start_tool_server().await?;
        self.run(Step::SetPermissionRequestHandler)?;
        self.run(Step::SetPermissionCheckHandler)?;
        self.run(Step::InitUsageAnalytics)?;
        app.track_update_outcome(&facts.version, facts.global_database_existed);
        self.run(Step::InitRunUptime)?;
        let checkpoints = self.every(interval(RUN_UPTIME_CHECKPOINT_INTERVAL_MS), |program| {
            program.run_in_event(Step::CheckpointRunUptime);
        });
        self.checkpoint_timer.set(Some(checkpoints));
        self.run(Step::StartHostMemorySampler)?;
        self.samples_memory.set(true);
        self.run(Step::StartDescriptorTableProbe)?;
        self.probes_descriptors.set(true);

        // Nothing waits between these, so no page asks for a part that is not there yet. A window whose making failed
        // half way still gets the two.
        let made = self.create_window();
        if let Some(window) = self.main_window() {
            let program = self.this();
            for step in [WindowStep::InitUpdater, WindowStep::InitAnnouncements] {
                app.run_with_window(&program, step, &window)?;
            }
        }
        self.gate.mark_complete();
        made?;
        self.hears_power.set(true);

        let client_id = app.resolve_client_id().await?;
        app.keep_client_id(&client_id);
        let previous_run = app.previous_run_props();
        if let Err(error) = self.run(Step::ReportAbandonedLaunches) {
            tracing::warn!("[AGENT-LAUNCH] Reading the launches a quit ended failed: {error}");
        }
        if let Err(error) = self.run(Step::ReportPtyHostStall) {
            tracing::warn!(
                "[pty-host] Reading the heartbeat stall the last quit ended failed: {error}"
            );
        }
        self.report_pending_gpu_escalation(&previous_run).await;
        let mut launch = UmamiProps::from([
            (
                "platform".to_owned(),
                PropValue::from(facts.platform.as_str()),
            ),
            ("arch".to_owned(), PropValue::from(facts.arch.as_str())),
            ("clientId".to_owned(), PropValue::from(client_id)),
        ]);
        launch.extend(previous_run);
        launch.extend(app.operating_system_props().await);
        self.usage.track_event("app_launch", Some(launch));
        self.run(Step::TrackSettingsSnapshot)?;
        let heartbeats = self.every(interval(HEARTBEAT_INTERVAL_MS), Self::track_heartbeat);
        self.heartbeat_timer.set(Some(heartbeats));
        self.run(Step::StartSignInKeepAlive)?;
        self.warm_credentials(Work::WarmGitLabCredentials, "gitlab_credential_warm");
        self.warm_credentials(Work::WarmBitbucketCredentials, "bitbucket_credential_warm");
        self.tidy_up().await;
        Ok(())
    }

    async fn take_shell_env(&self) {
        self.startup_timer.phase("restoreShellEnv");
        let restored = self.app.restore_shell_env().await;
        if let Err(error) = restored.and_then(|shell| self.app.adopt_shell_env(shell)) {
            tracing::warn!("[APP] restoreShellEnv failed: {error}");
        }
        self.startup_timer.end_phase("restoreShellEnv");
    }

    async fn start_tool_server(&self) -> Result<(), StepError> {
        let address = ToolServerAddress::from_settings(&self.app.settings());
        match self.app.start_tool_server(&self.this(), address).await {
            Ok(()) => self.has_tool_server.set(true),
            Err(error) => {
                tracing::error!("[APP] Failed to start MCP HTTP server: {error}");
                self.app.tool_server_failed(&error);
            }
        }
        self.run(Step::SetToolRelay)?;
        self.tool_server_settled.set(true);
        Ok(())
    }

    fn warm_credentials(&self, work: Work, stage: &'static str) {
        let warmed = self.app.begin(&self.this(), work);
        let reporter = self.pull_request_reports.clone();
        self.tasks.spawn(Box::pin(async move {
            if let Err(error) = warmed.await {
                let details = ChokepointDetails {
                    tags: Tags::from([("stage".to_owned(), stage.to_owned())]),
                    ..ChokepointDetails::default()
                };
                reporter.report(&error, details);
            }
        }));
    }

    /// What earlier runs left. The original also loads the React DevTools here.
    async fn tidy_up(&self) {
        let facts = &self.facts;
        if !facts.launch.is_ephemeral && !facts.is_packaged {
            if facts.is_dev && !facts.is_test {
                self.startup_timer.phase("reapZombieElectron");
                let reaped = self.app.begin(&self.this(), Work::ReapZombies);
                let (done, finished) = oneshot::channel::<()>();
                // A task of its own: a slow search goes on when the start no longer waits for it.
                self.tasks.spawn(Box::pin(async move {
                    if let Err(error) = reaped.await {
                        tracing::warn!("[REAPER] scan failed: {error}");
                    }
                    drop(done);
                }));
                // After the limit the start goes on, and so does the search.
                let _ = self.within(REAP_CAP, finished).await;
                self.startup_timer.end_phase("reapZombieElectron");
            }
            self.begin_timed(
                Work::PruneStaleWorktreeProjects,
                "pruneStaleWorktreeProjects",
                "[APP] Failed to prune stale worktree projects:",
            );
        }
        if !facts.launch.is_ephemeral && !facts.is_test {
            self.begin_timed(
                Work::SweepBrowserData,
                "sweepBrowserPartitions",
                "[browser-partition] startup sweep failed:",
            );
        }
    }

    /// Begins work whose time is measured, and whose failure is only logged.
    fn begin_timed(&self, work: Work, label: &'static str, failure: &'static str) {
        self.startup_timer.phase(label);
        let begun = self.app.begin(&self.this(), work);
        let startup_timer = self.startup_timer.clone();
        self.tasks.spawn(Box::pin(async move {
            if let Err(error) = begun.await {
                tracing::warn!("{failure} {error}");
            }
            startup_timer.end_phase(label);
        }));
    }
}

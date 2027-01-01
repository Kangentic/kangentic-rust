//! The real parts of the developer tools, from `kangentic-devtools`.

use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_devtools::lag::host::LagJournalHost;
use kangentic_devtools::lag::journal::{
    LagJournalLaunchFacts, LagJournalOptions, lag_journal_directory,
};
use kangentic_devtools::lag::stall_profiler::StallProfiler;
use kangentic_devtools::preview::lockfile::{Lockfiles, WriteLockfile};
use kangentic_devtools::server::InspectionServer;
use kangentic_devtools::terminal::composed_width_sampler::{
    COMPOSED_SAMPLE_DELAY, ComposedWidthSampler, SampleSource,
};
use kangentic_devtools::terminal::trace::{
    TERMINAL_TRACE_MAX_BYTES, TerminalTraceListener, persist_terminal_trace,
    terminal_trace_file_path,
};
use kangentic_diagnostics::logs::append_queue::AppendQueue;
use serde_json::{Map, Value};
use tokio::runtime::Handle;

use super::{Bridge, Machinery};

/// The trace of the terminals, which belongs to the sessions (`terminal-trace.ts`).
pub trait TerminalTrace: Send + Sync {
    /// `addTerminalTraceListener(listener)`
    fn add_listener(&self, listener: TerminalTraceListener);

    /// `recordTerminalTrace(sessionId, event, detail, ts)`
    fn record(&self, session_id: &str, event: &str, detail: Map<String, Value>, at_ms: i64);
}

/// What listens to the trace of the terminals.
pub struct TerminalRecorders {
    trace: Arc<dyn TerminalTrace>,
    persist: TerminalTraceListener,
    sampler: Arc<ComposedWidthSampler>,
}

impl TerminalRecorders {
    /// `sessions` is the session manager, or None while there is none.
    #[must_use]
    pub fn new(
        trace: Arc<dyn TerminalTrace>,
        sessions: SampleSource,
        queue: AppendQueue,
        launch: &Launch,
        clock: Arc<dyn Clock>,
        runtime: Handle,
    ) -> Self {
        let file = terminal_trace_file_path(&launch.config_dir, launch.platform);
        let samples = Arc::clone(&trace);
        let record = Arc::new(move |session_id: &str, sample| {
            if let Ok(Value::Object(detail)) = serde_json::to_value(sample) {
                samples.record(session_id, "composed-sample", detail, clock.now_ms());
            }
        });
        let sampler = ComposedWidthSampler::new(sessions, record, COMPOSED_SAMPLE_DELAY, runtime);
        Self {
            trace,
            persist: persist_terminal_trace(queue, file, TERMINAL_TRACE_MAX_BYTES),
            sampler: Arc::new(sampler),
        }
    }

    pub fn listen(&self) {
        self.trace.add_listener(Arc::clone(&self.persist));
        let sampler = Arc::clone(&self.sampler);
        self.trace
            .add_listener(Arc::new(move |entry| sampler.traced(entry)));
    }

    /// Drops the samples that wait.
    pub fn dispose(&self) {
        self.sampler.dispose();
    }
}

/// What is known of this start of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub config_dir: String,
    pub platform: Platform,
    pub started_at_ms: i64,
    pub pid: u32,
    /// `app.getVersion()`
    pub version: String,
    /// The versions of what the app runs on, by name. The original has those of Electron, Node and Chrome.
    pub runs_on: IndexMap<String, String>,
}

impl Launch {
    fn facts(
        &self,
        ephemeral_preview: bool,
        diagnostics: IndexMap<String, bool>,
    ) -> LagJournalLaunchFacts {
        let own = ("kangentic".to_owned(), self.version.clone());
        LagJournalLaunchFacts {
            versions: std::iter::once(own).chain(self.runs_on.clone()).collect(),
            platform: self.platform.as_str().to_owned(),
            arch: node_architecture(std::env::consts::ARCH).to_owned(),
            ephemeral_preview,
            diagnostics,
        }
    }
}

/// `process.arch`
fn node_architecture(architecture: &str) -> &str {
    match architecture {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "ia32",
        other => other,
    }
}

/// The parts, made by the app.
pub struct SystemMachinery {
    pub launch: Launch,
    /// Attaches to the page of the main window or lets go of it. The page can also come later.
    pub attach: Box<dyn Fn(bool) + Send + Sync>,
    pub terminals: TerminalRecorders,
    pub journal: Arc<LagJournalHost>,
    /// It writes below [`stall_profile_directory`](kangentic_devtools::lag::stall_profiler::stall_profile_directory).
    pub stall_profiler: Arc<StallProfiler>,
    pub server: InspectionServer,
    pub lockfiles: Lockfiles,
    /// The runtime the journal and the profiler run in. The profiler watches this one.
    pub runtime: Handle,
    /// The runtime the server answers on. On the one that is watched, a long answer would count as a stall of the app.
    pub server_runtime: Handle,
}

impl Machinery for SystemMachinery {
    fn listen_to_terminals(&self) {
        self.terminals.listen();
    }

    fn stop_sampling(&self) {
        self.terminals.dispose();
    }

    fn start_journal(&self, is_ephemeral_preview: bool, developer_flags: IndexMap<String, bool>) {
        let _entered = self.runtime.enter();
        let launch = &self.launch;
        let directory = lag_journal_directory(&launch.config_dir, launch.platform);
        let options =
            LagJournalOptions::new(directory, launch.platform, launch.started_at_ms, launch.pid);
        (self.journal).start(
            options,
            &launch.facts(is_ephemeral_preview, developer_flags),
        );
    }

    fn stop_journal(&self, reason: &str) {
        self.journal.stop(reason);
    }

    fn is_profiling(&self) -> bool {
        self.stall_profiler.is_running()
    }

    fn start_profiler(&self) {
        let _entered = self.runtime.enter();
        self.stall_profiler.start();
    }

    fn stop_profiler(&self) {
        self.stall_profiler.stop();
    }

    fn start_server(&self) -> Option<u16> {
        let _entered = self.server_runtime.enter();
        self.server.start()
    }

    fn stop_server(&self) {
        self.server.stop();
    }

    fn write_lockfile(&self, bridge: &Bridge) {
        self.lockfiles.write(WriteLockfile {
            project_root: &bridge.project_root,
            port: bridge.port,
            worktree_path: &bridge.worktree_path,
            project_id: &bridge.project_id,
            pid: self.launch.pid,
            kangentic_version: &self.launch.version,
        });
    }

    fn remove_lockfile(&self, project_root: &str) {
        self.lockfiles.remove(project_root);
    }

    fn attach_page(&self) {
        (self.attach)(true);
    }

    fn detach_page(&self) {
        (self.attach)(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_of_a_launch_name_the_app_first_and_the_computer_as_node_does() {
        let launch = Launch {
            config_dir: "/config".to_owned(),
            platform: Platform::MacOs,
            started_at_ms: 0,
            pid: 1,
            version: "0.74.0".to_owned(),
            runs_on: IndexMap::from([("webview".to_owned(), "1.2".to_owned())]),
        };
        let facts = launch.facts(true, IndexMap::from([("stallProfiler".to_owned(), false)]));
        let versions: Vec<_> = facts
            .versions
            .iter()
            .map(|(name, version)| (&**name, &**version))
            .collect();
        assert_eq!(versions, [("kangentic", "0.74.0"), ("webview", "1.2")]);
        assert_eq!(facts.platform, "darwin");
        assert!(facts.ephemeral_preview);
        assert_eq!(node_architecture("x86_64"), "x64");
        assert_eq!(node_architecture("aarch64"), "arm64");
        assert_eq!(node_architecture("riscv64"), "riscv64");
    }
}

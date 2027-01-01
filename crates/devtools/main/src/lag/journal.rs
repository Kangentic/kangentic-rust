//! One file per launch with everything that held the app up, so a restart does not erase it.
//!
//! The first five minutes go to `<launch>.launch.jsonl`, which never turns over. The rest goes to
//! `<launch>.jsonl`, which does at 8 MB. Each line is one JSON object with a `type` and the time as `at`.

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_diagnostics::lag::event_loop_lag::{
    DELAY_BACKSTOP_MS, DelayWindow, EventLoopLagReport, EventLoopLagSpike, LagMonitor, LagRecord,
    LagSpan, SlowSyncWork,
};
use kangentic_diagnostics::logs::append_queue::AppendQueue;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use super::stall_profiler::StallProfileSummary;
use crate::{file_time, iso_string, lock};

pub const LAUNCH_FILE_SUFFIX: &str = ".launch.jsonl";
pub const RUN_FILE_SUFFIX: &str = ".jsonl";
const LAUNCH_WINDOW_MS: i64 = 5 * 60_000;
const RUN_FILE_MAX_BYTES: u64 = 8 * 1024 * 1024;
const JOURNAL_LABEL: &str = "diag:lag-journal";

/// The process a record is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LagJournalProcess {
    Main,
    PtyHost,
    Worker,
    Renderer,
}

impl LagJournalProcess {
    fn of_source(relayed_from: &str) -> Self {
        match relayed_from {
            "pty-host" => Self::PtyHost,
            "worker" => Self::Worker,
            "renderer" => Self::Renderer,
            _ => Self::Main,
        }
    }

    fn of_label(label: &str) -> Self {
        match label.split_once(':') {
            Some(("pty-host", _)) => Self::PtyHost,
            Some(("worker", _)) => Self::Worker,
            _ => Self::Main,
        }
    }
}

/// What the first line says about the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LagJournalLaunchFacts {
    /// By program: `kangentic` and whatever it runs on.
    pub versions: IndexMap<String, String>,
    pub platform: String,
    pub arch: String,
    pub ephemeral_preview: bool,
    /// Which developer switches were on.
    pub diagnostics: IndexMap<String, bool>,
}

/// One moment of the start of the app: `StartupMark` of `startup-timer.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupMark {
    pub label: String,
    pub elapsed_ms: Number,
}

/// A script's part in a long frame: `RendererLongFrameScript` of `lag-recorder.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLongFrameScript {
    #[serde(rename = "sourceURL")]
    pub source_url: String,
    pub source_function_name: String,
    pub invoker_type: String,
    pub invoker: String,
    pub duration_ms: Number,
    pub forced_layout_ms: Number,
}

/// A frame of the window that took too long: `RendererLongFrame` of `lag-recorder.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLongFrame {
    pub at: String,
    pub duration_ms: Number,
    pub blocking_ms: Number,
    pub render_ms: Number,
    pub style_layout_ms: Number,
    pub scripts: Vec<RendererLongFrameScript>,
}

/// What the window recorded since it was last asked: the answer of `takeRendererLagRecords`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererLagRecords {
    pub spikes: Vec<EventLoopLagSpike>,
    pub long_frames: Vec<RendererLongFrame>,
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum Line<'record> {
    Launch {
        at: String,
        launch_id: &'record str,
        pid: u32,
        #[serde(flatten)]
        facts: &'record LagJournalLaunchFacts,
    },
    Startup {
        at: String,
        marks: &'record [StartupMark],
    },
    Spike {
        at: &'record str,
        process: LagJournalProcess,
        lag_ms: Number,
    },
    Span {
        at: &'record str,
        process: LagJournalProcess,
        label: &'record str,
        ms: Number,
    },
    Window {
        at: &'record str,
        process: LagJournalProcess,
        max_ms: Number,
        p99_ms: Number,
        mean_ms: Number,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<&'record str>,
    },
    Stall {
        at: &'record str,
        process: LagJournalProcess,
        summary: &'record StallProfileSummary,
    },
    LongFrame {
        at: &'record str,
        process: LagJournalProcess,
        frame: &'record RendererLongFrame,
    },
    Exit {
        at: String,
        reason: &'record str,
    },
}

/// `lagJournalDirectory(configDir)`
#[must_use]
pub fn lag_journal_directory(config_dir: &str, platform: Platform) -> String {
    platform.join(&[config_dir, "logs", "lag"])
}

/// `launchIdOf(startedAtMs, pid)`. Ids sort by when the app started.
#[must_use]
pub fn launch_id_of(started_at_ms: i64, pid: u32) -> String {
    format!("{}-{pid}", file_time(started_at_ms))
}

/// Which launch a journal is of, and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LagJournalOptions {
    pub directory: String,
    pub platform: Platform,
    pub launch_started_at_ms: i64,
    pub pid: u32,
    pub launch_window_ms: i64,
    pub max_run_file_bytes: u64,
}

impl LagJournalOptions {
    /// With the times and sizes the app uses.
    #[must_use]
    pub fn new(directory: String, platform: Platform, launch_started_at_ms: i64, pid: u32) -> Self {
        Self {
            directory,
            platform,
            launch_started_at_ms,
            pid,
            launch_window_ms: LAUNCH_WINDOW_MS,
            max_run_file_bytes: RUN_FILE_MAX_BYTES,
        }
    }
}

thread_local! {
    /// Whether this thread is writing a line. Writing is timed too, so a slow write makes a record of its own,
    /// and that one is dropped.
    static IS_WRITING: Cell<bool> = const { Cell::new(false) };
}

/// The journal of this launch.
pub struct LagJournal {
    launch_id: String,
    options: LagJournalOptions,
    queue: AppendQueue,
    monitor: Arc<LagMonitor>,
    clock: Arc<dyn Clock>,
    last_long_frame_at: Mutex<String>,
}

impl LagJournal {
    #[must_use]
    pub fn new(
        options: LagJournalOptions,
        queue: AppendQueue,
        monitor: Arc<LagMonitor>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            launch_id: launch_id_of(options.launch_started_at_ms, options.pid),
            options,
            queue,
            monitor,
            clock,
            last_long_frame_at: Mutex::default(),
        }
    }

    #[must_use]
    pub fn launch_id(&self) -> &str {
        &self.launch_id
    }

    fn in_launch_window(&self) -> bool {
        self.clock.now_ms() - self.options.launch_started_at_ms < self.options.launch_window_ms
    }

    fn write(&self, line: &Line<'_>) {
        if IS_WRITING.replace(true) {
            return;
        }
        self.monitor.time_sync_work(JOURNAL_LABEL, || {
            let line = serde_json::to_value(line).unwrap_or_default();
            let text = format!("{}\n", js::stringify(&line));
            if self.in_launch_window() {
                self.queue.append(&self.file(LAUNCH_FILE_SUFFIX), text);
            } else {
                let (file, max_bytes) =
                    (self.file(RUN_FILE_SUFFIX), self.options.max_run_file_bytes);
                self.queue.append_with_rotation(&file, text, max_bytes);
            }
        });
        IS_WRITING.set(false);
    }

    fn file(&self, suffix: &str) -> String {
        let name = format!("{}{suffix}", self.launch_id);
        self.options
            .platform
            .join(&[&self.options.directory, &name])
    }

    /// `recordLaunch(facts)`
    pub fn record_launch(&self, facts: &LagJournalLaunchFacts) {
        self.write(&Line::Launch {
            at: iso_string(self.options.launch_started_at_ms),
            launch_id: &self.launch_id,
            pid: self.options.pid,
            facts,
        });
    }

    /// `backfill(report)`: writes what the monitor kept from before the journal started.
    pub fn backfill(&self, report: &EventLoopLagReport) {
        for spike in &report.recent_spikes {
            self.write_spike(spike, LagJournalProcess::Main);
        }
        for work in &report.recent_slow_sync_work {
            self.write_span(work, LagJournalProcess::Main);
        }
        for work in &report.recent_relayed_slow_sync_work {
            self.write_span(work, LagJournalProcess::of_label(&work.label));
        }
        for window in &report.recent_delay_windows {
            self.write_window(window, LagJournalProcess::Main);
        }
    }

    /// `recordLag(record, relayedFrom)`
    pub fn record_lag(&self, record: &LagRecord, relayed_from: Option<&str>) {
        let source = relayed_from.filter(|source| !source.is_empty());
        let process = source.map_or(LagJournalProcess::Main, LagJournalProcess::of_source);
        match record {
            LagRecord::Spike(spike) => self.write_spike(spike, process),
            LagRecord::Span(LagSpan {
                relayed: true,
                work,
            }) if source.is_none() => {
                self.write_span(work, LagJournalProcess::of_label(&work.label));
            }
            LagRecord::Span(LagSpan { work, .. }) => self.write_span(work, process),
            LagRecord::Window(window) => self.write_window(window, process),
        }
    }

    fn write_spike(&self, spike: &EventLoopLagSpike, process: LagJournalProcess) {
        self.write(&Line::Spike {
            at: &spike.at,
            process,
            lag_ms: spike.lag_ms,
        });
    }

    fn write_span(&self, work: &SlowSyncWork, process: LagJournalProcess) {
        self.write(&Line::Span {
            at: &work.at,
            process,
            label: &work.label,
            ms: work.ms,
        });
    }

    /// After the first minutes a window counts only when something held it, or a tool noted it.
    fn write_window(&self, window: &DelayWindow, process: LagJournalProcess) {
        let note = window.note.as_deref().filter(|note| !note.is_empty());
        if window.max_ms < DELAY_BACKSTOP_MS && note.is_none() && !self.in_launch_window() {
            return;
        }
        self.write(&Line::Window {
            at: &window.at,
            process,
            max_ms: window.max_ms,
            p99_ms: window.p99_ms,
            mean_ms: window.mean_ms,
            note,
        });
    }

    /// `recordStall(summary)`
    pub fn record_stall(&self, summary: &StallProfileSummary) {
        self.write(&Line::Stall {
            at: &summary.detected_at,
            process: LagJournalProcess::Main,
            summary,
        });
    }

    /// `recordStartup(marks)`
    pub fn record_startup(&self, marks: &[StartupMark]) {
        self.write(&Line::Startup {
            at: iso_string(self.clock.now_ms()),
            marks,
        });
    }

    /// `recordRenderer(records)`. A frame no later than the last one written was handed over before.
    pub fn record_renderer(&self, records: &RendererLagRecords) {
        for spike in &records.spikes {
            self.write_spike(spike, LagJournalProcess::Renderer);
        }
        let mut last_at = lock(&self.last_long_frame_at);
        for frame in &records.long_frames {
            if js::compare_units(&frame.at, &last_at).is_le() {
                continue;
            }
            last_at.clone_from(&frame.at);
            self.write(&Line::LongFrame {
                at: &frame.at,
                process: LagJournalProcess::Renderer,
                frame,
            });
        }
    }

    /// `recordExit(reason)`
    pub fn record_exit(&self, reason: &str) {
        self.write(&Line::Exit {
            at: iso_string(self.clock.now_ms()),
            reason,
        });
    }
}

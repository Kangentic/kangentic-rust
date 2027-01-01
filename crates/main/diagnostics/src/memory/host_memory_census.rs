//! Who holds the computer's memory when it runs low on Windows.
//!
//! At the start of a low spell the terminals' process counts what each group of processes reserves. This
//! sorts the ones of a task by where its card is, and makes words of the sums. Only those words can leave the
//! computer, at most once in 7 days. The names of the processes go to the log here and nowhere else.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::error_reporting::ErrorReporting;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ReportLevel,
};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_analytics::analytics::run_uptime::AtomicWriteJson;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::{RepositoryError, SwimlaneRepository, TaskRepository};
use kangentic_pty_output::process_tag::census::{
    CensusDetail, CensusSum, CensusTaggedSum, HostMemoryCensus, HostMemoryCensusRequest,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::SwimlaneRole;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::clock::{MeasuringClock, iso_string};
use crate::lock;
use crate::memory::process_metrics::AppProcesses;

/// How long the terminals' process has for an answer. It needs about 30 ms.
pub const HOST_MEMORY_CENSUS_TIMEOUT: Duration = Duration::from_secs(20);
/// Between two reports of one computer.
pub const HOST_MEMORY_CENSUS_SEND_INTERVAL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

const BYTES_PER_MB: f64 = 1024.0 * 1024.0;
const BYTES_PER_GB: f64 = 1024.0 * BYTES_PER_MB;

/// Where the card of a process is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CensusTaskStanding {
    MidBoard,
    /// In To Do or Done, or in the archive.
    Terminal,
    /// On no open board. A Command Terminal's processes are here too.
    Unknown,
}

/// `classifyTaskAcrossOpenProjects(taskId)`, with the databases of the open projects.
pub fn classify_task_across_open_projects<'a>(
    databases: impl IntoIterator<Item = &'a Connection>,
    task_id: &str,
) -> Result<CensusTaskStanding, RepositoryError> {
    for database in databases {
        let Some(task) = TaskRepository::new(database, &SystemStamps).get_by_id(task_id)? else {
            continue;
        };
        if task
            .archived_at
            .is_some_and(|archived_at| !archived_at.is_empty())
        {
            return Ok(CensusTaskStanding::Terminal);
        }
        let column =
            SwimlaneRepository::new(database, &SystemStamps).get_by_id(&task.swimlane_id)?;
        let role = column.and_then(|column| column.role);
        let is_terminal =
            role.is_some_and(|role| role == SwimlaneRole::Todo || role == SwimlaneRole::Done);
        return Ok(if is_terminal {
            CensusTaskStanding::Terminal
        } else {
            CensusTaskStanding::MidBoard
        });
    }
    Ok(CensusTaskStanding::Unknown)
}

/// `bucketCensusBytes(bytes)`, in GB.
#[must_use]
pub fn bucket_census_bytes(bytes: f64) -> &'static str {
    match bytes / BYTES_PER_GB {
        gigabytes if gigabytes <= 0.0 => "0",
        gigabytes if gigabytes < 0.5 => "<0.5",
        gigabytes if gigabytes < 1.0 => "0.5-1",
        gigabytes if gigabytes < 2.0 => "1-2",
        gigabytes if gigabytes < 4.0 => "2-4",
        gigabytes if gigabytes < 8.0 => "4-8",
        gigabytes if gigabytes < 16.0 => "8-16",
        gigabytes if gigabytes < 32.0 => "16-32",
        _ => "32+",
    }
}

/// `bucketCensusCount(count)`
#[must_use]
pub const fn bucket_census_count(count: u32) -> &'static str {
    match count {
        0 => "0",
        1..=4 => "1-4",
        5..=19 => "5-19",
        20..=99 => "20-99",
        _ => "100+",
    }
}

/// Whose a process is, in the order of a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CensusGroup {
    Kangentic,
    LivePty,
    KangenticChildren,
    /// Of a task whose agent runs, but outside that agent's terminal.
    MidBoardBesideSession,
    MidBoardNoSession,
    TerminalTask,
    UnknownTag,
    OtherSameUser,
}

impl CensusGroup {
    pub const ALL: [Self; 8] = [
        Self::Kangentic,
        Self::LivePty,
        Self::KangenticChildren,
        Self::MidBoardBesideSession,
        Self::MidBoardNoSession,
        Self::TerminalTask,
        Self::UnknownTag,
        Self::OtherSameUser,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Kangentic => "kangentic",
            Self::LivePty => "live_pty",
            Self::KangenticChildren => "kangentic_children",
            Self::MidBoardBesideSession => "mid_board_beside_session",
            Self::MidBoardNoSession => "mid_board_no_session",
            Self::TerminalTask => "terminal_task",
            Self::UnknownTag => "unknown_tag",
            Self::OtherSameUser => "other_same_user",
        }
    }
}

type PartOf = fn(&CensusTaggedSum) -> CensusSum;

/// [`CensusGroup::MidBoardBesideSession`] in parts, by who started each process.
const BESIDE_SESSION_SPLIT: [(&str, PartOf); 6] = [
    ("earlier_session", |tagged| tagged.earlier_session),
    ("earlier_agent", |tagged| tagged.earlier_agent),
    ("earlier_unlabeled", |tagged| tagged.earlier_unlabeled),
    ("parent_gone", |tagged| tagged.parent_gone),
    ("parent_gone_repeated", |tagged| tagged.parent_gone_repeated),
    ("parent_gone_unlabeled", |tagged| {
        tagged.parent_gone_unlabeled
    }),
];

const fn group_of(standing: CensusTaskStanding, has_live_session: bool) -> CensusGroup {
    match (standing, has_live_session) {
        (CensusTaskStanding::Terminal, _) => CensusGroup::TerminalTask,
        (CensusTaskStanding::Unknown, _) => CensusGroup::UnknownTag,
        (CensusTaskStanding::MidBoard, true) => CensusGroup::MidBoardBesideSession,
        (CensusTaskStanding::MidBoard, false) => CensusGroup::MidBoardNoSession,
    }
}

/// The group of each of the census's tasks, in its order.
pub fn groups_of<E>(
    census: &HostMemoryCensus,
    classify: impl Fn(&str) -> Result<CensusTaskStanding, E>,
) -> Result<Vec<CensusGroup>, E> {
    let group = |tagged: &CensusTaggedSum| {
        Ok(group_of(
            classify(&tagged.task_id)?,
            tagged.has_live_session,
        ))
    };
    census.tagged.iter().map(group).collect()
}

/// `bucketCensus(result, classify)`: the words of a report. `groups` is from [`groups_of`].
#[must_use]
pub fn bucket_census(census: &HostMemoryCensus, groups: &[CensusGroup]) -> Tags {
    let tagged = || groups.iter().zip(&census.tagged);
    let sum = |sums: &mut dyn Iterator<Item = CensusSum>| {
        sums.fold(CensusSum { bytes: 0, count: 0 }, |total, sum| CensusSum {
            bytes: total.bytes + sum.bytes,
            count: total.count + sum.count,
        })
    };
    let mut tags = Tags::new();
    tags.insert(
        "census".to_owned(),
        if census.failed { "failed" } else { "ok" }.to_owned(),
    );
    let mut add = |name: &str, sum: CensusSum| {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a computer has far under 2^53 bytes"
        )]
        let bytes = sum.bytes as f64;
        tags.insert(format!("{name}_gb"), bucket_census_bytes(bytes).to_owned());
        tags.insert(
            format!("{name}_count"),
            bucket_census_count(sum.count).to_owned(),
        );
    };
    for group in CensusGroup::ALL {
        let of_tasks = tagged()
            .filter(|(of, _)| **of == group)
            .map(|(_, tagged)| CensusSum {
                bytes: tagged.bytes,
                count: tagged.count,
            });
        let total = match group {
            CensusGroup::Kangentic => census.kangentic,
            CensusGroup::LivePty => census.live_pty,
            CensusGroup::KangenticChildren => census.kangentic_children,
            CensusGroup::OtherSameUser => census.other_same_user,
            _ => sum(&mut { of_tasks }),
        };
        add(group.as_str(), total);
    }
    let split = CensusGroup::MidBoardBesideSession;
    for (part, part_of) in BESIDE_SESSION_SPLIT {
        let of_tasks = tagged().filter(|(of, _)| **of == split);
        let total = sum(&mut of_tasks.map(|(_, tagged)| part_of(tagged)));
        add(&format!("{}_{part}", split.as_str()), total);
    }
    tags.insert(
        "unmeasured_count".to_owned(),
        bucket_census_count(census.unmeasured_count).to_owned(),
    );
    tags
}

/// `censusLine(tags)`: the same words as one line for the log.
#[must_use]
pub fn census_line(tags: &Tags) -> String {
    let word = |name: &str| tags.get(name).map_or("undefined", String::as_str);
    let entry = |name: &str, key: &str| {
        let (gigabytes, count) = (word(&format!("{key}_gb")), word(&format!("{key}_count")));
        format!("{name} {gigabytes} GB ({count})")
    };
    let mut parts = vec![word("census").to_owned()];
    for group in CensusGroup::ALL {
        let name = group.as_str();
        parts.push(entry(name, name));
        if group == CensusGroup::MidBoardBesideSession {
            parts.extend(
                BESIDE_SESSION_SPLIT.map(|(part, _)| entry(part, &format!("{name}_{part}"))),
            );
        }
    }
    parts.push(format!("unmeasured {}", word("unmeasured_count")));
    parts.join(", ")
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a computer has far under 2^53 bytes"
)]
fn megabytes(bytes: u64) -> f64 {
    js::round(bytes as f64 / BYTES_PER_MB)
}

fn detail_text(row: &CensusDetail) -> String {
    let mut notes = vec![format!("{} MB", megabytes(row.bytes))];
    notes.extend(row.predates_session.map(|is_earlier| {
        if is_earlier {
            "earlier session"
        } else {
            "this session"
        }
        .to_owned()
    }));
    notes.extend(row.link_broken.then(|| "parent gone".to_owned()));
    format!("{} ({})", row.label, notes.join(", "))
}

/// `censusDetailLines(result, classify)`: the largest processes of each task, one line for each. They are for
/// the log on this computer alone.
#[must_use]
pub fn census_detail_lines(census: &HostMemoryCensus, groups: &[CensusGroup]) -> Vec<String> {
    let rows = groups.iter().zip(&census.tagged);
    let mut rows: Vec<_> = rows
        .filter(|(_, tagged)| !tagged.detail.is_empty())
        .collect();
    rows.sort_by(|(group, sum), (other_group, other_sum)| {
        group.cmp(other_group).then(other_sum.bytes.cmp(&sum.bytes))
    });
    let line = |(group, sum): (&CensusGroup, &CensusTaggedSum)| {
        format!(
            "{} task {} ({} MB in {}): {}",
            group.as_str(),
            js::first_units(&sum.task_id, 8),
            megabytes(sum.bytes),
            sum.count,
            sum.detail
                .iter()
                .map(detail_text)
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    rows.into_iter().map(line).collect()
}

/// One census: the words, and the lines for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostMemoryCensusReading {
    pub tags: Tags,
    pub detail_lines: Vec<String>,
}

#[derive(Default)]
struct LastSent {
    is_loaded: bool,
    at_ms: Option<i64>,
}

/// `createHostMemoryCensusSendRecord(filePath)`: when a report last went, kept on disk because a low spell
/// can outlast a run.
pub struct HostMemoryCensusSendRecord {
    files: Arc<dyn Files>,
    atomic_write_json: AtomicWriteJson,
    path: String,
    last_sent: Mutex<LastSent>,
}

impl HostMemoryCensusSendRecord {
    /// `path` is `<configDir>/host-memory-census.json`.
    #[must_use]
    pub fn new(files: Arc<dyn Files>, atomic_write_json: AtomicWriteJson, path: &str) -> Self {
        Self {
            files,
            atomic_write_json,
            path: path.to_owned(),
            last_sent: Mutex::default(),
        }
    }

    /// A file that is missing or cannot be read costs one early report.
    fn read(&self) -> Option<i64> {
        let record: Value = serde_json::from_str(&self.files.read_text(&self.path).ok()?).ok()?;
        js::parse_date(record.get("lastSentAt")?.as_str()?, &TimeZone::UTC)
    }

    /// A report in the future is one of a clock that was set back, and holds nothing up.
    #[must_use]
    pub fn is_due(&self, now_ms: i64) -> bool {
        let mut last_sent = lock(&self.last_sent);
        if !last_sent.is_loaded {
            *last_sent = LastSent {
                is_loaded: true,
                at_ms: self.read(),
            };
        }
        last_sent.at_ms.is_none_or(|at_ms| {
            at_ms > now_ms || now_ms - at_ms >= HOST_MEMORY_CENSUS_SEND_INTERVAL_MS
        })
    }

    /// Holds for this run even when the file cannot be written.
    pub fn mark_sent(&self, now_ms: i64) {
        *lock(&self.last_sent) = LastSent {
            is_loaded: true,
            at_ms: Some(now_ms),
        };
        let record = json!({ "lastSentAt": iso_string(now_ms) });
        // Without the file the next start may send one event too early.
        let _ = (self.atomic_write_json)(Path::new(&self.path), &record);
    }
}

/// Where a census goes.
pub trait CensusReports: Send + Sync {
    /// Whether the report was handed over.
    fn report(&self, tags: &Tags) -> bool;
    /// For the next report of anything else.
    fn keep_on_scope(&self, tags: &Tags);
    /// The census could not be asked for or got no answer.
    fn report_failure(&self, error: &Caught);
}

/// The app's error reports.
pub struct ReportedCensus {
    reporting: ErrorReporting,
    failures: ChokepointReporter,
}

impl ReportedCensus {
    #[must_use]
    pub fn new(reporting: ErrorReporting) -> Self {
        let failures = ChokepointReporter::new("host_memory_census", Arc::new(reporting.clone()));
        Self {
            reporting,
            failures,
        }
    }
}

impl CensusReports for ReportedCensus {
    fn report(&self, tags: &Tags) -> bool {
        self.reporting.report_host_memory_census(tags.clone())
    }

    fn keep_on_scope(&self, tags: &Tags) {
        self.reporting.set_host_memory_census(tags.clone());
    }

    fn report_failure(&self, error: &Caught) {
        let details = ChokepointDetails {
            tags: IndexMap::from([("stage".to_owned(), "census_request".to_owned())]),
            level: ReportLevel::Warning,
            ..ChokepointDetails::default()
        };
        self.failures.report(error, details);
    }
}

/// Asks the terminals' process for a census, and waits no longer than the time given.
pub type HostMemoryCensusRequester = Arc<
    dyn Fn(
            HostMemoryCensusRequest,
            Duration,
        ) -> BoxFuture<'static, Result<HostMemoryCensus, Caught>>
        + Send
        + Sync,
>;

/// Says where a task's card is.
pub type ClassifyTask = Box<dyn Fn(&str) -> Result<CensusTaskStanding, Caught> + Send + Sync>;

/// What a census asks the app for.
pub struct HostMemoryCensusOptions {
    pub platform: Platform,
    /// `None` until the terminals' process runs.
    pub requester: Box<dyn Fn() -> Option<HostMemoryCensusRequester> + Send + Sync>,
    pub processes: Arc<dyn AppProcesses>,
    /// The names an agent's own process has.
    pub agent_process_names: Box<dyn Fn() -> Vec<String> + Send + Sync>,
    /// [`classify_task_across_open_projects`], over the open projects.
    pub classify: ClassifyTask,
    pub reports: Arc<dyn CensusReports>,
    pub send_record: HostMemoryCensusSendRecord,
    pub clock: Arc<dyn MeasuringClock>,
}

/// `createHostMemoryCensus(deps)`: takes one census at a time, and only on Windows.
pub struct HostMemoryCensusTaker {
    options: HostMemoryCensusOptions,
    is_running: AtomicBool,
    has_sent_failed: AtomicBool,
}

/// Ends a census, also one that was given up halfway.
struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl HostMemoryCensusTaker {
    #[must_use]
    pub const fn new(options: HostMemoryCensusOptions) -> Self {
        Self {
            options,
            is_running: AtomicBool::new(false),
            has_sent_failed: AtomicBool::new(false),
        }
    }

    /// `measure()`: one census now, for the log and the answer. `None` when none can start. It is reported
    /// nowhere, and is there for a development build.
    pub async fn measure(&self) -> Result<Option<HostMemoryCensusReading>, Caught> {
        let options = &self.options;
        if !options.platform.is_windows() {
            return Ok(None);
        }
        let Some(ask) = (options.requester)() else {
            return Ok(None);
        };
        if self.is_running.swap(true, Ordering::Acquire) {
            return Ok(None);
        }
        let _running = Running(&self.is_running);
        let own = options.processes.list().into_iter();
        let request = HostMemoryCensusRequest {
            electron_pids: own
                .filter_map(|process| u32::try_from(process.pid.as_i64()?).ok())
                .collect(),
            agent_process_names: (options.agent_process_names)(),
        };
        let census = ask(request, HOST_MEMORY_CENSUS_TIMEOUT).await?;
        if !census.supported {
            return Ok(None);
        }
        let groups = groups_of(&census, &options.classify)?;
        let tags = bucket_census(&census, &groups);
        tracing::warn!("[host-memory] census {}", census_line(&tags));
        let detail_lines = census_detail_lines(&census, &groups);
        for line in &detail_lines {
            tracing::warn!("[host-memory] census detail {line}");
        }
        Ok(Some(HostMemoryCensusReading { tags, detail_lines }))
    }

    /// `onSpellStart()`: one census, and its report when one is due. A census that failed is reported once in
    /// a run and does not use up the 7 days.
    pub async fn on_spell_start(&self) {
        let reports = &self.options.reports;
        let tags = match self.measure().await {
            Ok(Some(reading)) => reading.tags,
            Ok(None) => return,
            Err(error) => return reports.report_failure(&error),
        };
        reports.keep_on_scope(&tags);
        if tags["census"] != "ok" {
            if !self.has_sent_failed.load(Ordering::Relaxed) {
                self.has_sent_failed
                    .store(reports.report(&tags), Ordering::Relaxed);
            }
            return;
        }
        let now_ms = self.options.clock.now_ms();
        if self.options.send_record.is_due(now_ms) && reports.report(&tags) {
            self.options.send_record.mark_sent(now_ms);
        }
    }
}

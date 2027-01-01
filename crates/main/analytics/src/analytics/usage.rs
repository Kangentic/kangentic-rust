//! Which features an install uses, how far a new user got, and how an update went.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_shared_domain::missing_file::is_not_found;
use serde_json::{Map, Value};

use super::client::Analytics;
use super::umami::UmamiProps;
use crate::js;
use crate::outside::{Clock, Files, json_from};
use crate::words::words;

words! {
    AnalyticsFeature {
        CommandTerminal = "command_terminal",
        WorktreeSession = "worktree_session",
        BoardProfile = "board_profile",
        PopoutWindow = "popout_window",
        BrowserPane = "browser_pane",
        McpServer = "mcp_server",
        MobileBridge = "mobile_bridge",
        UsageDashboard = "usage_dashboard",
        QuickFind = "quick_find",
        Settings = "settings",
        AgentMonitor = "agent_monitor",
        SemanticMemory = "semantic_memory",
        Dictation = "dictation",
        Backlog = "backlog",
        ChangesPanel = "changes_panel",
        ConversationViewer = "conversation_viewer",
        BoardIntegration = "board_integration",
        PullRequest = "pull_request",
        Workflow = "workflow",
    }
}

words! {
    OnboardingMilestone {
        FirstProject = "first_project",
        FirstTask = "first_task",
        FirstSpawn = "first_spawn",
        FirstTaskComplete = "first_task_complete",
    }
}

words! {
    /// Whether this is the version's first run.
    FirstRunAfterUpdate {
        Yes = "yes",
        No = "no",
        Unknown = "unknown",
    }
}

const MAX_REPORTED_ARTIFACT_DOMAINS: usize = 100;

/// What the install has done before. Names and values another version wrote are kept as they are.
#[derive(Debug, Default)]
struct UsageFlags {
    milestones: Map<String, Value>,
    feature_first_use: Map<String, Value>,
    last_run_version: Option<String>,
    reported_artifact_domains: Option<Vec<String>>,
    /// Whether the original made them with every member named, which fixes the order it writes them in.
    has_every_member: bool,
    /// JavaScript writes members in the order they were first set.
    domains_come_first: bool,
}

impl UsageFlags {
    fn read(file: &Value) -> Self {
        let flags = |name| match file.get(name) {
            Some(Value::Object(flags)) => flags.clone(),
            _ => Map::new(),
        };
        let domains = file
            .get("reportedArtifactDomains")
            .and_then(Value::as_array);
        Self {
            milestones: flags("milestones"),
            feature_first_use: flags("featureFirstUse"),
            last_run_version: js::text_member(file, "lastRunVersion").map(str::to_owned),
            reported_artifact_domains: domains.map(|domains| {
                let texts = domains.iter().filter_map(Value::as_str);
                texts.map(str::to_owned).collect()
            }),
            has_every_member: true,
            domains_come_first: false,
        }
    }

    fn to_json(&self) -> String {
        let version = (
            "lastRunVersion",
            self.last_run_version.clone().map(Value::from),
        );
        let domains = self.reported_artifact_domains.clone();
        let domains = ("reportedArtifactDomains", domains.map(Value::from));
        let (third, fourth) = if self.domains_come_first {
            (domains, version)
        } else {
            (version, domains)
        };
        js::stringify_pretty(&js::object([
            ("milestones", Some(Value::Object(self.milestones.clone()))),
            (
                "featureFirstUse",
                Some(Value::Object(self.feature_first_use.clone())),
            ),
            third,
            fourth,
        ]))
    }
}

/// Writes the flags in the order they are handed over, without holding up the caller.
pub trait FlagWriter: Send + Sync {
    fn write(&self, path: PathBuf, text: String);
}

/// Writes on a thread of its own. A write that fails is dropped, as in the original: the next one
/// carries everything.
pub struct BackgroundFlagWriter {
    writes: std::sync::mpsc::Sender<(PathBuf, String)>,
}

impl BackgroundFlagWriter {
    /// # Errors
    /// When the thread cannot start.
    pub fn start(files: Arc<dyn Files>) -> io::Result<Self> {
        let (writes, waiting) = std::sync::mpsc::channel::<(PathBuf, String)>();
        std::thread::Builder::new()
            .name("usage-flags".to_owned())
            .spawn(move || {
                for (path, text) in waiting {
                    // The next write holds all the flags again.
                    let _ = files.write(&path, &text);
                }
            })?;
        Ok(Self { writes })
    }
}

impl FlagWriter for BackgroundFlagWriter {
    fn write(&self, path: PathBuf, text: String) {
        let _ = self.writes.send((path, text));
    }
}

/// Where the counts go. [`Analytics`] in the app.
pub trait UsageEvents: Send + Sync {
    fn track_event(&self, name: &str, props: Option<UmamiProps>);

    /// The install's anonymous id, once it is known.
    fn client_id(&self) -> Option<String>;
}

impl UsageEvents for Analytics {
    fn track_event(&self, name: &str, props: Option<UmamiProps>) {
        Self::track_event(self, name, props);
    }

    fn client_id(&self) -> Option<String> {
        Self::client_id(self)
    }
}

/// Counts each feature once a day and once ever. One for the whole app.
pub struct UsageAnalytics {
    analytics: Arc<dyn UsageEvents>,
    clock: Arc<dyn Clock>,
    files: Arc<dyn Files>,
    writer: Box<dyn FlagWriter>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The flags and their file. Empty until [`UsageAnalytics::init`].
    flags: Option<(UsageFlags, PathBuf)>,
    file_was_missing: bool,
    /// The day each feature was last counted.
    used_day: HashMap<AnalyticsFeature, String>,
    first_run_of_version: Option<FirstRunAfterUpdate>,
}

fn props<const COUNT: usize>(members: [(&str, &str); COUNT]) -> UmamiProps {
    let members = members.into_iter();
    members
        .map(|(name, value)| (name.to_owned(), value.into()))
        .collect()
}

impl UsageAnalytics {
    #[must_use]
    pub fn new(
        analytics: Arc<dyn UsageEvents>,
        clock: Arc<dyn Clock>,
        files: Arc<dyn Files>,
        writer: Box<dyn FlagWriter>,
    ) -> Self {
        Self {
            analytics,
            clock,
            files,
            writer,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn persist(&self, state: &State) {
        if let Some((flags, path)) = &state.flags {
            self.writer.write(path.clone(), flags.to_json());
        }
    }

    /// An event that is sent once in an install's life says which install.
    fn track_once_ever(&self, name: &str, mut props: UmamiProps) {
        let client_id = self.analytics.client_id().filter(|id| !id.is_empty());
        if let Some(client_id) = client_id {
            props.insert("clientId".to_owned(), client_id.into());
        }
        self.analytics.track_event(name, Some(props));
    }

    /// Reads the flags. A file that cannot be read starts them over.
    pub fn init(&self, flags_file: &Path) {
        let read = self.files.read(flags_file);
        let mut state = self.state();
        state.file_was_missing = matches!(&read, Err(error) if is_not_found(error));
        let flags = read.ok().and_then(|bytes| json_from(&bytes));
        let flags = flags.as_ref().map(UsageFlags::read).unwrap_or_default();
        state.flags = Some((flags, flags_file.to_owned()));
    }

    /// Whether this artifact site has yet to be reported. True once for each.
    pub fn claim_artifact_domain_report(&self, domain: &str) -> bool {
        let mut state = self.state();
        let Some((flags, _)) = &mut state.flags else {
            return false;
        };
        let reported = flags
            .reported_artifact_domains
            .as_deref()
            .unwrap_or_default();
        if reported.iter().any(|known| known == domain)
            || reported.len() >= MAX_REPORTED_ARTIFACT_DOMAINS
        {
            return false;
        }
        if !flags.has_every_member
            && flags.reported_artifact_domains.is_none()
            && flags.last_run_version.is_none()
        {
            flags.domains_come_first = true;
        }
        let reported = flags.reported_artifact_domains.get_or_insert_default();
        reported.push(domain.to_owned());
        self.persist(&state);
        true
    }

    pub fn track_feature_used(&self, feature: AnalyticsFeature) {
        let mut day = js::iso_time(self.clock.now());
        day.truncate(10);
        let mut state = self.state();
        if state.used_day.get(&feature) != Some(&day) {
            state.used_day.insert(feature, day);
            let used = props([("feature", feature.as_str())]);
            self.analytics.track_event("feature_used", Some(used));
        }
        let Some((flags, _)) = &mut state.flags else {
            return;
        };
        if js::is_truthy(flags.feature_first_use.get(feature.as_str())) {
            return;
        }
        let first_use = &mut flags.feature_first_use;
        first_use.insert(feature.as_str().to_owned(), Value::Bool(true));
        self.track_once_ever("feature_first_use", props([("feature", feature.as_str())]));
        self.persist(&state);
    }

    pub fn track_milestone(&self, step: OnboardingMilestone) {
        let mut state = self.state();
        let Some((flags, _)) = &mut state.flags else {
            return;
        };
        if js::is_truthy(flags.milestones.get(step.as_str())) {
            return;
        }
        flags
            .milestones
            .insert(step.as_str().to_owned(), Value::Bool(true));
        self.track_once_ever("onboarding_milestone", props([("step", step.as_str())]));
        self.persist(&state);
    }

    /// Compares the version that ran last with this one. `global_db_existed` tells an install from
    /// before these flags apart from a new one. `trigger` is what began the install of this version, or `unknown`.
    pub fn track_update_outcome(
        &self,
        current_version: &str,
        global_db_existed: bool,
        trigger: &str,
    ) {
        let mut state = self.state();
        let file_was_missing = state.file_was_missing;
        let Some((flags, _)) = &mut state.flags else {
            return;
        };
        let previous_version = flags.last_run_version.replace(current_version.to_owned());
        let is_same = previous_version.as_deref() == Some(current_version);
        state.first_run_of_version = Some(if is_same {
            FirstRunAfterUpdate::No
        } else {
            FirstRunAfterUpdate::Yes
        });
        if is_same {
            return;
        }
        if let Some(previous) = previous_version.filter(|version| !version.is_empty()) {
            let result = if is_version_downgrade(&previous, current_version) {
                "rolled_back"
            } else {
                "applied"
            };
            let outcome = props([
                ("result", result),
                ("fromVersion", previous.as_str()),
                ("toVersion", current_version),
                ("trigger", trigger),
            ]);
            self.analytics.track_event("update_outcome", Some(outcome));
        } else if file_was_missing && !global_db_existed {
            self.analytics.track_event("first_launch", None);
        }
        self.persist(&state);
    }

    #[must_use]
    pub fn first_run_after_update(&self) -> FirstRunAfterUpdate {
        self.state()
            .first_run_of_version
            .unwrap_or(FirstRunAfterUpdate::Unknown)
    }
}

#[must_use]
pub const fn bucket_task_count(count: u64) -> &'static str {
    match count {
        0 => "0",
        1..=9 => "1-9",
        10..=49 => "10-49",
        50..=199 => "50-199",
        _ => "200+",
    }
}

fn is_version_downgrade(from: &str, to: &str) -> bool {
    let parts = |version: &str| {
        version
            .split('.')
            .map(js::parse_int_or_zero)
            .collect::<Vec<f64>>()
    };
    let (from, to) = (parts(from), parts(to));
    let part = |parts: &[f64], index: usize| parts.get(index).copied().unwrap_or(0.0);
    (0..from.len().max(to.len()))
        .map(|index| (part(&from, index), part(&to, index)))
        .find(|(from, to)| from != to)
        .is_some_and(|(from, to)| to < from)
}

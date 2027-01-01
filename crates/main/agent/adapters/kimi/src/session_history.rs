//! Finds the file a session is written to, and the session a launch started.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_target::{
    CliPlace, cli_path_for_target, place_from_stored,
};
use kangentic_agent_common::files::EntryKind;
use kangentic_agent_launch::disk::path_store_evidence;
use kangentic_agent_launch::launch::next_first_message_scan_delay_ms;
use kangentic_shared_types::{SessionIdStoreEvidence, StoredCliTarget};

use super::home::KimiHome;
use super::wire::{WireParseOptions, parse_wire_jsonl};
use crate::machine::modified_ms;
use crate::{SessionIdSearch, SessionReading, blocking};

/// How far the clock of a folder may be behind the one of the launch.
const SPAWN_CLOCK_SLACK_MS: i64 = 5_000;
const DISTRO_SPAWN_CLOCK_SLACK_MS: i64 = 30_000;

const LOCATE_ATTEMPTS: usize = 20;
const LOCATE_WAIT: Duration = Duration::from_millis(500);

/// Reads what is added to one session's file, part by part.
pub struct KimiHistoryParser {
    home: Arc<KimiHome>,
    detail_cap: usize,
    reports_background_commands: bool,
    open_tool_names: HashMap<String, String>,
}

impl KimiHistoryParser {
    /// `createParse(options)`
    #[must_use]
    pub fn new(home: Arc<KimiHome>, detail_cap: usize, reports_background_commands: bool) -> Self {
        Self {
            home,
            detail_cap,
            reports_background_commands,
            open_tool_names: HashMap::new(),
        }
    }

    pub fn parse(&mut self, content: &str) -> SessionReading {
        let options = WireParseOptions {
            clock: &*self.home.machine.clock,
            detail_cap: self.detail_cap,
            model_by_alias: Some(&|alias| self.home.model_by_alias(alias)),
            open_tool_names: Some(&mut self.open_tool_names),
            reports_background_commands: self.reports_background_commands,
        };
        parse_wire_jsonl(content, options)
    }
}

fn spawn_clock_slack_ms(place: Option<&CliPlace>) -> i64 {
    match place {
        Some(CliPlace::Wsl(_)) => DISTRO_SPAWN_CLOCK_SLACK_MS,
        _ => SPAWN_CLOCK_SLACK_MS,
    }
}

impl KimiHome {
    /// `KimiSessionHistoryParser.parse(content, mode)`: a text on its own, with every tool called `Bash`.
    #[must_use]
    pub fn parse_history(&self, content: &str, detail_cap: usize) -> SessionReading {
        let options = WireParseOptions {
            clock: &*self.machine.clock,
            detail_cap,
            model_by_alias: Some(&|alias| self.model_by_alias(alias)),
            open_tool_names: None,
            reports_background_commands: false,
        };
        parse_wire_jsonl(content, options)
    }

    /// `KimiSessionHistoryParser.locate(options)`: waits up to 10 seconds for the file. `None` for an SSH host,
    /// whose files are not here.
    pub async fn locate(
        self: &Arc<Self>,
        agent_session_id: &str,
        cli_target: Option<&StoredCliTarget>,
    ) -> Option<String> {
        let place = cli_target.and_then(place_from_stored);
        if place.as_ref().is_some_and(CliPlace::is_ssh) {
            return None;
        }
        for _ in 0..LOCATE_ATTEMPTS {
            let (home, id, place) = (Arc::clone(self), agent_session_id.to_owned(), place.clone());
            let found = blocking(move || home.locate_wire_file(&id, place.as_ref())).await;
            if found.is_some() {
                return found;
            }
            tokio::time::sleep(LOCATE_WAIT).await;
        }
        None
    }

    /// `KimiSessionHistoryParser.captureSessionIdFromFilesystem(options)`: looks for a new session in the folder,
    /// until there is one or the time for it is over. Kimi lists a session at its first message.
    pub async fn capture_session_id(
        self: &Arc<Self>,
        search: &SessionIdSearch,
        capture_ceiling_ms: i64,
    ) -> Option<String> {
        let place = search.cli_target.as_ref().and_then(place_from_stored);
        if place.as_ref().is_some_and(CliPlace::is_ssh) {
            return None;
        }
        let floor_ms = search.spawned_at_ms - spawn_clock_slack_ms(place.as_ref());
        let (home, cwd, there) = (Arc::clone(self), search.cwd.clone(), place.clone());
        let work_dirs = blocking(move || home.cli_work_dirs(&cwd, there.as_ref())).await;
        let work_dirs = Arc::new(work_dirs);
        let mut attempts = 0;
        while search.max_attempts.is_none_or(|most| attempts < most) {
            attempts += 1;
            let claimed = search.claimed_session_ids.clone();
            let (home, work_dirs, place) =
                (Arc::clone(self), Arc::clone(&work_dirs), place.clone());
            let newest = move || {
                // Asked for just before the look, so that little time is left for another capture to take one.
                let claimed = claimed.map(|claimed| claimed()).unwrap_or_default();
                home.newest_session_since(&work_dirs, floor_ms, place.as_ref(), &claimed)
            };
            let found = blocking(newest).await;
            if found.is_some() {
                return found;
            }
            let now_ms = self.machine.clock.now_ms();
            let delay_ms =
                next_first_message_scan_delay_ms(search.spawned_at_ms, now_ms, capture_ceiling_ms)?;
            tokio::time::sleep(Duration::from_millis(delay_ms.unsigned_abs())).await;
            if search
                .should_continue
                .as_ref()
                .is_some_and(|goes_on| !goes_on())
            {
                return None;
            }
        }
        None
    }

    /// `KimiSessionHistoryParser.storeEvidence(options)`: whether Kimi's list holds a session of this launch, or
    /// with no time of a launch, whether there is a list.
    #[must_use]
    pub fn store_evidence(
        &self,
        cwd: &str,
        cli_target: Option<&StoredCliTarget>,
        spawned_at_ms: Option<i64>,
        claimed_session_ids: &HashSet<String>,
    ) -> SessionIdStoreEvidence {
        let place = cli_target.and_then(place_from_stored);
        let place = place.as_ref();
        if place.is_some_and(CliPlace::is_ssh) {
            return SessionIdStoreEvidence::Unknown;
        }
        let index_path = self.session_index_path(place);
        let evidence = path_store_evidence(&*self.machine.disk, &index_path, EntryKind::File);
        let Some(spawned_at_ms) =
            spawned_at_ms.filter(|_| evidence == SessionIdStoreEvidence::Present)
        else {
            return evidence;
        };
        if self.machine.disk.open(&index_path).is_err() {
            return SessionIdStoreEvidence::Unknown;
        }
        let floor_ms = spawned_at_ms - spawn_clock_slack_ms(place);
        let work_dirs = self.cli_work_dirs(cwd, place);
        match self.newest_session_since(&work_dirs, floor_ms, place, claimed_session_ids) {
            Some(_) => SessionIdStoreEvidence::Present,
            None => SessionIdStoreEvidence::Absent,
        }
    }

    /// The ways Kimi may have written the folder.
    fn cli_work_dirs(&self, cwd: &str, place: Option<&CliPlace>) -> Vec<String> {
        if place.is_some() {
            return vec![cli_path_for_target(cwd, place, self.platform())];
        }
        let mut spellings = vec![cwd.to_owned()];
        spellings.extend(self.machine.disk.real_path(cwd));
        spellings
    }

    /// The last session of the folder that is not taken, when it was made after `floor_ms`. Only that one is looked
    /// at, because those before it are older. One whose folder is gone is passed over.
    fn newest_session_since(
        &self,
        cli_work_dirs: &[String],
        floor_ms: i64,
        place: Option<&CliPlace>,
        claimed: &HashSet<String>,
    ) -> Option<String> {
        let sessions = self.sessions_for_work_dir(cli_work_dirs, place);
        let mut candidates = sessions
            .into_iter()
            .rev()
            .filter(|session| !claimed.contains(&session.session_id));
        candidates.find_map(|session| {
            let created_ms = self.created_ms(&session.session_dir)?;
            Some((created_ms >= floor_ms as f64).then_some(session.session_id))
        })?
    }

    /// `stat.birthtimeMs > 0 ? stat.birthtimeMs : stat.mtimeMs`. Some Linux file systems keep no time of creation.
    fn created_ms(&self, folder: &str) -> Option<f64> {
        let created_ms = self.machine.file_times.created_ms(folder).ok()?;
        match created_ms.filter(|created_ms| *created_ms > 0) {
            Some(created_ms) => Some(created_ms as f64),
            None => Some(modified_ms(&self.machine.disk.stat(folder).ok()?)),
        }
    }
}

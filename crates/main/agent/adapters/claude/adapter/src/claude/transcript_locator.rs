//! `transcript-locator.ts`: where a conversation's file is, wherever Claude wrote it.
//!
//! Claude files a conversation under the folder it started in, and goes on writing there when it is resumed from
//! another. A path made from the folder a session runs in now can then name a file that is not there. So every read
//! asks here, which looks in this order:
//!
//! 1. The path Claude reported, when it names this conversation and is there.
//! 2. The path for the folder the session runs in.
//! 3. Where it was found before.
//! 4. The parents of that folder.
//! 5. Every folder with conversations. One listing answers for 30 seconds, and so does not finding one.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::agent::cli_target::{CliPlace, cli_path_for_target, host_path_for_target};
use kangentic_agent_common::files::{is_not_a_directory, is_not_found};
use kangentic_agent_launch::bounded::{BoundedLruOptions, touch_bounded};
use kangentic_agent_launch::folders::list_project_folders;
use kangentic_shared_domain::js;

use crate::Machine;
use crate::turns::{Turns, locked};

use super::physical_path::physical_path;
use super::transcript_parser::{claude_project_slug, locate_claude_transcript_file};

const MISS_RETRY_MS: i64 = 30_000;
const LISTING_LIFE_MS: i64 = 30_000;
const LOCATED_LIMIT: usize = 512;
const LOCATED_BYTE_BUDGET: u64 = 64 * 1024;

/// Which conversation, and what is known about where it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClaudeTranscriptQuery {
    pub agent_session_id: String,
    /// The folder the session runs in now, as this computer names it.
    pub cwd: String,
    /// Where Claude ran, when it was not this computer.
    pub place: Option<CliPlace>,
    /// The file Claude reported for this conversation, which may be gone.
    pub reported_path: Option<String>,
}

impl ClaudeTranscriptQuery {
    #[must_use]
    pub fn new(agent_session_id: impl Into<String>, cwd: impl Into<String>) -> Self {
        Self {
            agent_session_id: agent_session_id.into(),
            cwd: cwd.into(),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn in_place(mut self, place: Option<CliPlace>) -> Self {
        self.place = place;
        self
    }

    #[must_use]
    pub fn reported(mut self, path: Option<String>) -> Self {
        self.reported_path = path;
        self
    }
}

#[derive(Debug)]
enum Located {
    Found(String),
    Missing { retry_at_ms: i64 },
}

/// The files with conversations under one folder of projects, by name. One name can be in several folders.
type Listing = HashMap<String, Vec<String>>;

#[derive(Debug, Clone)]
struct Listed {
    expires_at_ms: i64,
    /// `None` when the folder could not be listed.
    files: Option<Arc<Listing>>,
}

#[derive(Debug, Default)]
struct Listings {
    by_root: HashMap<String, Listed>,
    /// How often one was forgotten. A listing that began before that is out of date, and is not kept.
    forgotten: u64,
}

struct Shared {
    machine: Machine,
    located: Mutex<IndexMap<String, Located>>,
    listings: Mutex<Listings>,
    searches: Turns,
    listing: Turns,
    /// The searches that [`ClaudeTranscriptLocator::peek`] started.
    started: Mutex<HashSet<String>>,
}

/// Finds conversations, and remembers where they were. The app has one, and a clone of it is the same one.
#[derive(Clone)]
pub struct ClaudeTranscriptLocator {
    shared: Arc<Shared>,
}

impl fmt::Debug for ClaudeTranscriptLocator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaudeTranscriptLocator")
            .finish_non_exhaustive()
    }
}

/// The paths a query names before any search, and what a search for it is remembered by.
struct StartingPoints {
    reported: Option<String>,
    derived: String,
    key: String,
}

impl ClaudeTranscriptLocator {
    #[must_use]
    pub fn new(machine: Machine) -> Self {
        let shared = Shared {
            machine,
            located: Mutex::default(),
            listings: Mutex::default(),
            searches: Turns::default(),
            listing: Turns::default(),
            started: Mutex::default(),
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    pub(crate) fn machine(&self) -> &Machine {
        &self.shared.machine
    }

    /// The conversation's file, or `None` when it is nowhere Claude could have put it.
    #[must_use]
    pub fn find(&self, query: &ClaudeTranscriptQuery) -> Option<String> {
        let shared = &*self.shared;
        let points = shared.starting_points(query);
        shared.without_a_search(&points).or_else(|| {
            shared
                .searches
                .take(&points.key, || shared.search_elsewhere(query, &points))
        })
    }

    /// The conversation's file, or the one for `cwd` when it is nowhere. A new session's file appears there, and
    /// everybody reads a missing file as an empty conversation.
    #[must_use]
    pub fn resolve(&self, query: &ClaudeTranscriptQuery) -> String {
        self.find(query)
            .unwrap_or_else(|| self.shared.derived(query, &query.cwd))
    }

    /// [`Self::resolve`] for those who ask every two seconds and cannot wait for a search. When nothing is known it
    /// starts one and answers the path for `cwd`, so a later call has the answer.
    #[must_use]
    pub fn peek(&self, query: &ClaudeTranscriptQuery) -> String {
        let shared = &self.shared;
        let points = shared.starting_points(query);
        if let Some(path) = shared.without_a_search(&points) {
            return path;
        }
        if !shared.is_miss_remembered(&points.key) && locked(&shared.started).insert(points.key.clone()) {
            let (locator, query, key) = (self.clone(), query.clone(), points.key.clone());
            let search = move || {
                let _ = locator.find(&query);
                locked(&locator.shared.started).remove(&key);
            };
            if std::thread::Builder::new().spawn(search).is_err() {
                locked(&shared.started).remove(&points.key);
            }
        }
        points.derived
    }

    /// The conversation's file where Claude's own `--resume` from `cwd` reads it: in the folder for `cwd` or for one
    /// of its parents, by the path given or the one with its links resolved. Anywhere else does not count.
    #[must_use]
    pub fn find_resume(&self, query: &ClaudeTranscriptQuery) -> Option<String> {
        let shared = &*self.shared;
        let at_cwd = shared.resume_file_from(query);
        if at_cwd.is_some() || query.place.is_some() {
            return at_cwd;
        }
        let resolved = shared.machine.platform.resolve(&[&query.cwd]);
        let physical = physical_path(&shared.machine, &resolved);
        if physical == resolved {
            return None;
        }
        shared.resume_file_from(&ClaudeTranscriptQuery {
            cwd: physical,
            ..query.clone()
        })
    }

    /// The names of the folders [`Self::find_resume`] looks in.
    #[must_use]
    pub fn resume_folder_names(&self, cwd: &str, place: Option<&CliPlace>) -> Vec<String> {
        let machine = &self.shared.machine;
        let mut folders = vec![cwd.to_owned()];
        folders.extend(machine.parents_of(cwd));
        if place.is_none() {
            let physical = physical_path(machine, &machine.platform.resolve(&[cwd]));
            let parents = machine.parents_of(&physical);
            folders.push(physical);
            folders.extend(parents);
        }
        let slug = |folder: &String| match place {
            Some(place) => claude_project_slug(&cli_path_for_target(folder, Some(place), machine.platform)),
            None => claude_project_slug(folder),
        };
        folders.iter().map(slug).collect()
    }
}

impl Machine {
    /// Every parent of a folder, the nearest first.
    fn parents_of(&self, folder: &str) -> Vec<String> {
        let next = |folder: &str| Some(self.platform.dirname(folder)).filter(|parent| parent != folder);
        std::iter::successors(next(folder), |folder| next(folder)).collect()
    }

    /// Whether something is there. A file that is locked or may not be read is, and reading it says so.
    fn is_present(&self, path: &str) -> bool {
        match self.disk.stat(path) {
            Ok(_) => true,
            Err(error) => !is_not_found(&error) && !is_not_a_directory(&error),
        }
    }

    /// `<config>/projects` for `<config>/projects/<folder>/<file>`.
    fn projects_root_of(&self, transcript_path: &str) -> String {
        self.platform.dirname(&self.platform.dirname(transcript_path))
    }
}

impl Shared {
    fn derived(&self, query: &ClaudeTranscriptQuery, cwd: &str) -> String {
        locate_claude_transcript_file(
            &query.agent_session_id,
            cwd,
            query.place.as_ref(),
            &self.machine.home,
            self.machine.platform,
        )
    }

    fn starting_points(&self, query: &ClaudeTranscriptQuery) -> StartingPoints {
        let derived = self.derived(query, &query.cwd);
        let root = self.machine.projects_root_of(&derived);
        StartingPoints {
            reported: self.reported_candidate(query),
            key: format!("{root}\0{}", query.agent_session_id),
            derived,
        }
    }

    /// The reported path, when it is an absolute one to this conversation's file in a folder of projects. One from
    /// before `/clear` names another conversation.
    fn reported_candidate(&self, query: &ClaudeTranscriptQuery) -> Option<String> {
        let platform = self.machine.platform;
        let reported = query.reported_path.as_deref().filter(|path| !path.is_empty())?;
        let path = host_path_for_target(reported, query.place.as_ref(), platform);
        let is_its_file = platform.is_absolute(&path)
            && platform.basename(&path) == format!("{}.jsonl", query.agent_session_id)
            && platform.basename(&self.machine.projects_root_of(&path)) == "projects";
        is_its_file.then_some(path)
    }

    /// The first three places. A file that was found and is gone is forgotten, and so is the listing that found it.
    fn without_a_search(&self, points: &StartingPoints) -> Option<String> {
        let mut known = points.reported.iter().chain([&points.derived]);
        if let Some(path) = known.find(|path| self.machine.is_present(path)) {
            return Some(path.clone());
        }
        let found = match locked(&self.located).get(&points.key)? {
            Located::Found(path) => path.clone(),
            Located::Missing { .. } => return None,
        };
        if self.machine.is_present(&found) {
            return Some(found);
        }
        locked(&self.located).shift_remove(&points.key);
        let mut listings = locked(&self.listings);
        listings
            .by_root
            .remove(&self.machine.projects_root_of(&points.derived));
        listings.forgotten += 1;
        None
    }

    fn is_miss_remembered(&self, key: &str) -> bool {
        let now_ms = self.machine.clock.now_ms();
        let located = locked(&self.located);
        matches!(located.get(key), Some(Located::Missing { retry_at_ms }) if *retry_at_ms > now_ms)
    }

    /// The last two places. Whoever waited for the same search takes what it left.
    fn search_elsewhere(&self, query: &ClaudeTranscriptQuery, points: &StartingPoints) -> Option<String> {
        if let Some(Located::Found(path)) = locked(&self.located).get(&points.key) {
            return Some(path.clone());
        }
        if self.is_miss_remembered(&points.key) {
            return None;
        }
        let found = self
            .first_parent_with(query)
            .or_else(|| self.newest_in_any_folder(&points.derived));
        let located = match &found {
            Some(path) => Located::Found(path.clone()),
            None => Located::Missing {
                retry_at_ms: self.machine.clock.now_ms() + MISS_RETRY_MS,
            },
        };
        let options = BoundedLruOptions {
            limit: LOCATED_LIMIT,
            byte_budget: LOCATED_BYTE_BUDGET,
            size_of: |located: &Located| match located {
                Located::Found(path) => js::length(path) as u64,
                Located::Missing { .. } => 0,
            },
            min_retained: 0,
        };
        touch_bounded(&mut locked(&self.located), points.key.clone(), located, &options);
        found
    }

    fn resume_file_from(&self, query: &ClaudeTranscriptQuery) -> Option<String> {
        let derived = self.derived(query, &query.cwd);
        if self.machine.is_present(&derived) {
            return Some(derived);
        }
        self.first_parent_with(query)
    }

    fn first_parent_with(&self, query: &ClaudeTranscriptQuery) -> Option<String> {
        let parents = self.machine.parents_of(&query.cwd).into_iter();
        parents
            .map(|parent| self.derived(query, &parent))
            // A guess counts only when the disk says it is there.
            .find(|candidate| self.machine.disk.stat(candidate).is_ok())
    }

    fn newest_in_any_folder(&self, derived: &str) -> Option<String> {
        let files = self.files_under(&self.machine.projects_root_of(derived))?;
        let mut newest: Option<(i128, &String)> = None;
        for candidate in files.get(self.machine.platform.basename(derived))? {
            let Ok(stat) = self.machine.disk.stat(candidate) else {
                continue;
            };
            if newest.is_none_or(|(modified_ns, _)| stat.modified_ns > modified_ns) {
                newest = Some((stat.modified_ns, candidate));
            }
        }
        newest.map(|(_, path)| path.clone())
    }

    fn files_under(&self, projects_root: &str) -> Option<Arc<Listing>> {
        self.listing.take(projects_root, || {
            let now_ms = self.machine.clock.now_ms();
            let forgotten_before = {
                let mut listings = locked(&self.listings);
                listings.by_root.retain(|_, listed| listed.expires_at_ms > now_ms);
                if let Some(listed) = listings.by_root.get(projects_root) {
                    return listed.files.clone();
                }
                listings.forgotten
            };
            let files = self.list(projects_root).map(Arc::new);
            let listed = Listed {
                expires_at_ms: now_ms + LISTING_LIFE_MS,
                files: files.clone(),
            };
            let mut listings = locked(&self.listings);
            if listings.forgotten == forgotten_before {
                listings.by_root.insert(projects_root.to_owned(), listed);
            }
            files
        })
    }

    fn list(&self, projects_root: &str) -> Option<Listing> {
        let (disk, platform) = (&*self.machine.disk, self.machine.platform);
        let mut files = Listing::new();
        for folder in list_project_folders(disk, platform, projects_root)? {
            for name in self.machine.names_in(&folder).unwrap_or_default() {
                if name.ends_with(".jsonl") {
                    let path = platform.join(&[&folder, &name]);
                    files.entry(name).or_default().push(path);
                }
            }
        }
        Some(files)
    }
}

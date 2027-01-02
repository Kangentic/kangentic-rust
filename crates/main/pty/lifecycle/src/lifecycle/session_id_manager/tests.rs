use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::testing::clock::ManualClock;
use crate::testing::log::StoryLog;
use crate::testing::steps;
use crate::testing::text::{expand, fold_all};

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

fn from_output(text: &str) -> Option<String> {
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)session id:\s+([0-9a-z-]{12})").unwrap());
    ID.captures(text).map(|found| found[1].to_owned())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum ScannerStep {
    Chunk(String),
    Scrollback(String),
    Reset,
}

#[test]
fn the_scanner_matches_the_original() {
    for case in kangentic_port_fixtures::load(CRATE, "session-id-scanner") {
        let mut scanner = case
            .argument::<Option<usize>>(0)
            .map_or_else(SessionIdScanner::default, SessionIdScanner::new);
        let mut story = Vec::new();
        for step in crate::testing::steps_at::<ScannerStep>(&case, 1) {
            let seen = RefCell::new(None);
            let spy = |text: &str| {
                *seen.borrow_mut() = Some(text.to_owned());
                from_output(text)
            };
            let found = match step {
                ScannerStep::Chunk(data) => scanner.scan_chunk(&expand(&data), spy, &[]),
                ScannerStep::Scrollback(data) => scan_scrollback(&expand(&data), spy, &[]),
                ScannerStep::Reset => {
                    scanner.reset();
                    None
                }
            };
            story.push(json!({ "found": found, "seen": seen.take() }));
        }
        case.assert_returns(&fold_all(Value::Array(story)));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Step {
    Spawn(String, String, String, Option<Vec<String>>),
    Answer(usize, Option<String>),
    Fail(usize),
    Ask(usize, String, f64),
    State(usize),
    File(String, f64),
    Prompt(String),
    Line(String, f64),
    Row(String, String),
    Refuse,
    Reported(String),
    Captured(String, SessionIdCaptureSource),
    Gone(String),
    Exit(String),
    Remove(String),
    Clear(String),
    Data(String, String, Vec<String>),
    Scrollback(String, String, Vec<String>),
    Advance(u64),
}

/// The session manager and the disk, as the recorder's fakes have them.
struct World {
    log: StoryLog,
    timers: Rc<Timers>,
    rows: RefCell<HashSet<String>>,
    reported: RefCell<HashSet<String>>,
    held: RefCell<HashMap<String, String>>,
    prompted: RefCell<HashSet<String>>,
    line_ran_at: RefCell<HashMap<String, f64>>,
    files: RefCell<Vec<FolderScanCandidate>>,
    scans: RefCell<Vec<(FolderScan, Option<FolderScanDone>)>>,
    /// Answers that came before `scan_folder` returned.
    early: RefCell<Vec<(FolderScanDone, Option<String>)>>,
    refuses: Cell<bool>,
    manager: RefCell<Weak<SessionIdManager>>,
}

impl World {
    fn manager(&self) -> Rc<SessionIdManager> {
        self.manager.borrow().upgrade().unwrap()
    }

    /// One pass over the files, and the next one a second later.
    fn poll(self: &Rc<Self>, scan: FolderScan, done: FolderScanDone, is_first: bool) {
        let found = self.files.borrow().clone().into_iter().find(|file| {
            let launched_at = scan.typed_line_ran_at_ms().unwrap_or(scan.spawned_at_ms);
            !scan.claimed_session_ids().contains(&file.agent_session_id)
                && file.started_at_ms >= scan.spawned_at_ms - 1_000.0
                && file.started_at_ms <= launched_at + 30_000.0
                && !scan.may_be_another_sessions(file)
        });
        if found.is_some() || self.timers.now_ms() - scan.spawned_at_ms > 298_000.0 {
            let found = found.map(|file| file.agent_session_id);
            if is_first {
                self.early.borrow_mut().push((done, found));
            } else {
                done(Ok(found));
            }
            return;
        }
        let world = self.clone();
        self.timers.after(Duration::from_secs(1), move || {
            if scan.should_continue() {
                world.poll(scan, done, false);
            } else {
                done(Ok(None));
            }
        });
    }
}

impl SessionIdHost for World {
    fn has_agent_session_id(&self, session_id: &str) -> bool {
        self.reported.borrow().contains(session_id)
    }

    fn notify_agent_session_id(
        &self,
        session_id: &str,
        agent_session_id: &str,
        source: SessionIdCaptureSource,
    ) {
        let now_ms = self.timers.now_ms();
        self.log.push(json!([
            "notify",
            now_ms,
            session_id,
            agent_session_id,
            source
        ]));
        if self.refuses.get() {
            return;
        }
        self.reported.borrow_mut().insert(session_id.to_owned());
        self.held
            .borrow_mut()
            .insert(session_id.to_owned(), agent_session_id.to_owned());
        self.manager().note_captured(session_id, source);
    }

    fn session_exists(&self, session_id: &str) -> bool {
        self.rows.borrow().contains(session_id)
    }

    fn agent_session_id_of(&self, session_id: &str) -> Option<String> {
        let held = self.held.borrow().get(session_id).cloned();
        held.filter(|_| self.session_exists(session_id))
    }

    fn claimed_session_ids_besides(&self, session_id: &str) -> HashSet<String> {
        let held = self.held.borrow();
        let others = held.iter().filter(|(holder, _)| *holder != session_id);
        others.map(|(_, id)| id.clone()).collect()
    }

    fn typed_line_ran_at(&self, session_id: &str) -> Option<f64> {
        let ran_at = self.line_ran_at.borrow().get(session_id).copied();
        ran_at.filter(|_| self.session_exists(session_id))
    }

    fn may_have_been_prompted(&self, session_id: &str) -> bool {
        !self.session_exists(session_id) || self.prompted.borrow().contains(session_id)
    }

    fn on_capture_window_passed(&self, session_id: &str) {
        self.log
            .push(json!(["window", self.timers.now_ms(), session_id]));
    }

    fn on_capture_outcome(&self, session_id: &str, outcome: SessionIdCaptureOutcome) {
        self.log.push(json!(["outcome", session_id, outcome]));
    }
}

/// What an agent declares.
struct Parser {
    parts: Option<Vec<String>>,
    world: Rc<World>,
}

impl Parser {
    fn has(&self, part: &str) -> bool {
        self.parts.iter().flatten().any(|one| one == part)
    }
}

impl AgentParser for Parser {
    fn session_id(&self) -> Option<&dyn SessionIdStrategy> {
        self.parts.is_some().then_some(self)
    }
}

impl SessionIdStrategy for Parser {
    fn reads_hook(&self) -> bool {
        self.has("hook")
    }

    fn reads_output(&self) -> bool {
        self.has("output")
    }

    fn find_in_output(&self, text: &str) -> Option<String> {
        from_output(text)
    }

    fn scans_folder(&self) -> bool {
        self.has("held") || self.has("poll")
    }

    fn scan_folder(&self, scan: FolderScan, done: FolderScanDone) {
        if self.has("held") {
            self.world.scans.borrow_mut().push((scan, Some(done)));
        } else {
            self.world.poll(scan, done, true);
        }
    }

    fn filesystem_match_within_spawn_window(&self) -> bool {
        self.has("window")
    }

    fn conversation_starts_at_first_prompt(&self) -> bool {
        self.has("prompt")
    }
}

/// The recorder's `state` step.
fn state_of(world: &World, index: usize) -> Value {
    let scans = world.scans.borrow();
    let Some((scan, _)) = scans.get(index) else {
        return Value::Null;
    };
    json!({
        "spawnedAt": scan.spawned_at_ms,
        "cwd": scan.cwd,
        "goesOn": scan.should_continue(),
        "claimed": scan.claimed_session_ids().into_iter().collect::<BTreeSet<_>>(),
        "lineRanAt": scan.typed_line_ran_at_ms(),
    })
}

fn finish(world: &World, index: usize, found: Result<Option<String>, Box<dyn Error>>) {
    let done = world
        .scans
        .borrow_mut()
        .get_mut(index)
        .and_then(|(_, done)| done.take());
    if let Some(done) = done {
        done(found);
    }
}

fn play(world: &Rc<World>, manager: &SessionIdManager, clock: &ManualClock, step: Step) -> Value {
    let now_ms = world.timers.now_ms();
    let parser = |parts| Parser {
        parts,
        world: world.clone(),
    };
    match step {
        Step::Spawn(session_id, agent_name, folder, parts) => {
            world.rows.borrow_mut().insert(session_id.clone());
            let parser = parser(parts);
            let distro =
                || serde_json::from_value(json!({ "kind": "wsl", "distro": "Ubuntu" })).unwrap();
            manager.init(SessionIdStart {
                session_id: &session_id,
                agent_parser: Some(&parser),
                cwd: &folder,
                agent_name: &agent_name,
                has_known_agent_session_id: parser.has("known"),
                cli_target: parser.has("wsl").then(distro),
                started_at_ms: None,
            });
            for (done, found) in world.early.take() {
                done(Ok(found));
            }
        }
        Step::Answer(index, found) => finish(world, index, Ok(found)),
        Step::Fail(index) => finish(world, index, Err("Error: boom".into())),
        Step::Ask(index, agent_session_id, offset) => {
            let file = FolderScanCandidate {
                agent_session_id,
                started_at_ms: now_ms + offset,
            };
            let scans = world.scans.borrow();
            return json!(
                scans
                    .get(index)
                    .is_some_and(|(scan, _)| scan.may_be_another_sessions(&file))
            );
        }
        Step::State(index) => return state_of(world, index),
        Step::File(agent_session_id, offset) => {
            world.files.borrow_mut().push(FolderScanCandidate {
                agent_session_id,
                started_at_ms: now_ms + offset,
            })
        }
        Step::Prompt(session_id) => drop(world.prompted.borrow_mut().insert(session_id)),
        Step::Line(session_id, delay) => {
            let mut line_ran_at = world.line_ran_at.borrow_mut();
            line_ran_at.insert(session_id, now_ms + delay);
        }
        Step::Row(session_id, id) => drop(world.held.borrow_mut().insert(session_id, id)),
        Step::Refuse => world.refuses.set(true),
        Step::Reported(session_id) => drop(world.reported.borrow_mut().insert(session_id)),
        Step::Captured(session_id, source) => manager.note_captured(&session_id, source),
        Step::Gone(session_id) => drop(world.rows.borrow_mut().remove(&session_id)),
        Step::Exit(session_id) => manager.note_exited(&session_id),
        Step::Remove(session_id) => manager.remove_session(&session_id),
        Step::Clear(session_id) => manager.clear_diagnostic(&session_id),
        Step::Data(session_id, data, parts) => {
            manager.on_data(&session_id, &data, Some(&parser(Some(parts))))
        }
        Step::Scrollback(session_id, data, parts) => {
            manager.scan_scrollback(&session_id, Some(&parser(Some(parts))), &data, &[]);
        }
        Step::Advance(milliseconds) => clock.advance(&world.timers, milliseconds),
    }
    Value::Null
}

fn compare(fixture: &str, platform: Platform) {
    for case in kangentic_port_fixtures::load(CRATE, fixture) {
        let (clock, timers) = ManualClock::with_timers();
        let world = Rc::new(World {
            log: StoryLog::default(),
            timers: timers.clone(),
            rows: RefCell::default(),
            reported: RefCell::default(),
            held: RefCell::default(),
            prompted: RefCell::default(),
            line_ran_at: RefCell::default(),
            files: RefCell::default(),
            scans: RefCell::default(),
            early: RefCell::default(),
            refuses: Cell::default(),
            manager: RefCell::default(),
        });
        let manager = SessionIdManager::new(timers, world.clone(), platform);
        *world.manager.borrow_mut() = Rc::downgrade(&manager);
        let mut story = Vec::new();
        for step in steps::<Step>(&case) {
            let answer = world
                .log
                .clone()
                .with_warnings(|| play(&world, &manager, &clock, step));
            let mut entries = world.log.take();
            if !answer.is_null() {
                entries.insert(0, answer);
            }
            story.push(entries);
        }
        case.assert_returns(&story);
    }
}

#[test]
fn stories_match_the_original_on_windows() {
    compare("session-ids-win32", Platform::Windows);
}

#[test]
fn stories_match_the_original_on_macos() {
    compare("session-ids-darwin", Platform::MacOs);
}

#[test]
fn stories_match_the_original_on_linux() {
    compare("session-ids-linux", Platform::Linux);
}

/// The shell of another session may run its line at any time in these four minutes, and its agent then makes such a file too.
#[test]
fn a_line_that_may_still_run_keeps_a_found_id_from_being_taken() {
    compare("newer/session-ids-longer-wait", Platform::Linux);
}

#[test]
fn random_stories_match_the_original() {
    compare("session-ids-random", Platform::Linux);
}

/// The timer of an earlier start outlives the session, and its report has no spawn to read the search from.
#[test]
fn a_report_of_a_session_that_is_gone_says_that_no_folder_was_searched() {
    let (clock, timers) = ManualClock::with_timers();
    let world = Rc::new(World {
        log: StoryLog::default(),
        timers: timers.clone(),
        rows: RefCell::default(),
        reported: RefCell::default(),
        held: RefCell::default(),
        prompted: RefCell::default(),
        line_ran_at: RefCell::default(),
        files: RefCell::default(),
        scans: RefCell::default(),
        early: RefCell::default(),
        refuses: Cell::default(),
        manager: RefCell::default(),
    });
    let manager = SessionIdManager::new(timers, world.clone(), Platform::Linux);
    *world.manager.borrow_mut() = Rc::downgrade(&manager);
    let spawn = || {
        let parts = Some(vec!["hook".to_owned()]);
        Step::Spawn(
            "s".to_owned(),
            "Agent".to_owned(),
            "/repo".to_owned(),
            parts,
        )
    };
    let steps = [
        spawn(),
        spawn(),
        Step::Remove("s".to_owned()),
        // Past the window, and then past the longest wait.
        Step::Advance(30_000),
        Step::Advance(300_000),
    ];
    world.log.clone().with_warnings(|| {
        for step in steps {
            play(&world, &manager, &clock, step);
        }
    });
    let outcomes: Vec<Value> = world
        .log
        .take()
        .into_iter()
        .filter(|entry| entry[0] == "outcome")
        .collect();
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    assert_eq!(outcomes[0][2]["kind"], "never");
    assert_eq!(outcomes[0][2]["filesystemScan"], "none");
}

//! What the helper does with files, against the originals run over the same disk and clock.

use crate::support;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::EventSink;
use kangentic_remote_link::helper::file_tail::{FileTail, FileTailLimits, StreamRange};
use kangentic_remote_link::helper::hook_watcher::{
    HookWatcher, HookWatcherLimits, fit_hook_record, published_names,
};
use kangentic_remote_link::helper::host_files::{FileKind, HostFiles};
use kangentic_remote_link::helper::json_patch::{JsonFilePatcher, apply_json_patch};
use kangentic_remote_link::helper::listening_ports::{
    is_reachable_through_localhost, parse_listening_ports, read_listening_ports,
};
use kangentic_remote_link::helper::program_versions::{
    list_installed_versions, program_directory_of, prune_old_versions,
};
use kangentic_remote_link::protocol::messages::{
    HostFileSearch, JsonPatchRequest, PtyEvent, WatchedFile,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use support::{DiskStep, MemoryFiles, START_MS};
use tokio::time::sleep;

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[test]
fn patches_json_as_the_original_does() {
    for case in cases("apply-json-patch") {
        let mut root: Map<String, Value> = case.argument(0);
        let patched = apply_json_patch(&mut root, &case.argument::<Vec<_>>(1));
        case.assert_returns(&match patched {
            Ok(changed) => json!({ "changed": changed, "root": root }),
            Err(error) => json!({ "error": error.to_string() }),
        });
    }
}

#[test]
fn lists_and_fits_hook_records() {
    for case in cases("published-names") {
        let names: Vec<String> = case.argument(0);
        case.assert_returns(&published_names(&names, &case.argument::<String>(1)));
    }
    for case in cases("fit-hook-record") {
        case.assert_returns(&fit_hook_record(case.argument(0), case.argument(1)));
    }
}

#[tokio::test]
async fn reads_the_listening_ports() {
    for case in cases("reachable-through-localhost") {
        case.assert_returns(&is_reachable_through_localhost(&case.argument::<String>(0)));
    }
    for case in cases("parse-listening-ports") {
        case.assert_returns(&parse_listening_ports(&case.argument::<String>(0)));
    }
    for case in cases("read-listening-ports") {
        let ports = read_listening_ports(&files_of(&case), &case.argument::<String>(0));
        match ports {
            Ok(ports) => case.assert_returns(&ports),
            Err(error) => case.assert_returns(&json!({ "failed": error.message })),
        }
    }
}

fn files_of(case: &Case) -> MemoryFiles {
    let disk = MemoryFiles::new();
    for (path, text) in case.files() {
        disk.write_text(path, text);
    }
    disk
}

#[tokio::test]
async fn finds_and_prunes_program_versions() {
    const YEAR_2026: f64 = 1_767_225_600_000.0;
    for case in cases("program-directory-of") {
        case.assert_returns(&program_directory_of("/work", &case.argument::<String>(0)));
    }
    for case in cases("installed-versions") {
        let disk = files_of(&case);
        for path in case.files().keys() {
            disk.set_modified(path, YEAR_2026);
        }
        let root: String = case.argument(0);
        let keep: HashSet<String> = case.argument(1);
        // The disk that was recorded lists names in order.
        let mut listed = list_installed_versions(&disk, &root).unwrap();
        listed.sort_by(|left, right| left.version.cmp(&right.version));
        let listed: Vec<Value> = listed
            .into_iter()
            .map(|installed| json!({ "version": installed.version, "completedAtMs": installed.completed_at_ms }))
            .collect();
        let mut removed =
            prune_old_versions(&disk, &root, &keep, case.argument(2), case.argument(3)).unwrap();
        removed.sort();
        case.assert_returns(&json!({ "listed": listed, "removed": removed }));
        let left = disk
            .entries()
            .into_iter()
            .filter(|(_, entry)| entry.kind == FileKind::File)
            .map(|(path, entry)| (path, String::from_utf8(entry.bytes()).unwrap()));
        case.assert_files(&left.collect());
    }
}

/// From the original's own test, whose files have ages.
#[tokio::test]
async fn lists_the_version_longest_out_of_use_first() {
    const DAY_MS: f64 = 86_400_000.0;
    let disk = MemoryFiles::new();
    let now = 100.0 * DAY_MS;
    for (version, age_days) in [("0.53.0", 1.0), ("0.51.0", 40.0), ("0.52.0", 10.0)] {
        let marker = format!("/host/{version}/.complete");
        disk.write_text(&marker, "");
        disk.set_modified(&marker, now - age_days * DAY_MS);
    }
    let listed = list_installed_versions(&disk, "/host").unwrap();
    let versions: Vec<&str> = listed
        .iter()
        .map(|installed| installed.version.as_str())
        .collect();
    assert_eq!(versions, ["0.51.0", "0.52.0", "0.53.0"]);
    let removed = prune_old_versions(&disk, "/host", &HashSet::new(), 30.0, now).unwrap();
    assert_eq!(removed, ["0.51.0"]);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    chunk_bytes: Option<usize>,
    final_chunks: Option<usize>,
    final_wait_ms: Option<u64>,
    search_delay_ms: Option<u64>,
    search_max_delay_ms: Option<u64>,
    max_content_json_bytes: Option<usize>,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Step {
    Advance {
        ms: u64,
    },
    During {
        call: String,
        path: String,
        steps: Vec<Step>,
    },
    Watch {
        session: String,
        files: Vec<WatchedFile>,
        #[serde(default)]
        searches: Vec<HostFileSearch>,
    },
    Unwatch {
        session: String,
    },
    Sizes {
        session: String,
    },
    Detach,
    Resume {
        lost: Option<Range>,
    },
    Room {
        events: Option<i64>,
    },
    Dispose,
    WatchHooks {
        session: String,
        directory: String,
        status_file: Option<String>,
    },
    UnwatchHooks {
        session: String,
    },
    Hold {
        held: bool,
    },
    Resend,
    Patch {
        request: JsonPatchRequest,
    },
    #[serde(untagged)]
    Disk(DiskStep),
}

#[derive(Clone, Copy, Deserialize)]
struct Range {
    from: u64,
    to: u64,
}

#[derive(Default)]
struct Told {
    facts: Vec<Value>,
    room: Option<i64>,
    emitted: u64,
}

/// What the original's `emit`, `maySend` and `streamOffset` do in the recording.
struct Sink {
    disk: MemoryFiles,
    told: Mutex<Told>,
}

impl Sink {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a small whole number"
    )]
    fn tell(&self, facts: &Value) {
        let mut told = json!({ "at": (self.disk.now_ms() - START_MS) as u64 });
        let members = facts.as_object().unwrap().clone();
        told.as_object_mut().unwrap().extend(members);
        self.told.lock().unwrap().facts.push(told);
    }
}

impl EventSink for Sink {
    fn emit(&self, event: PtyEvent) -> u64 {
        let mut event = event.0;
        if let Some(Value::String(data)) = event.get_mut("data")
            && data.len() > 200
        {
            *data = format!("{} #{:x}", data.len(), crc32fast::hash(data.as_bytes()));
        }
        self.tell(&json!({ "event": event }));
        let mut told = self.told.lock().unwrap();
        told.emitted += 1;
        told.room = told.room.map(|room| room - 1);
        (told.emitted - 1) * 1000
    }

    fn may_send(&self) -> bool {
        self.told.lock().unwrap().room.is_none_or(|room| room > 0)
    }
}

struct World {
    disk: MemoryFiles,
    sink: Arc<Sink>,
    tail: FileTail,
    hooks: HookWatcher,
    patcher: Arc<JsonFilePatcher>,
    during: Mutex<Vec<(String, Vec<Step>)>>,
    own: OnceLock<Weak<World>>,
}

impl World {
    fn new(limits: &Limits) -> Arc<Self> {
        let disk = MemoryFiles::new();
        let files: Arc<dyn HostFiles> = Arc::new(disk.clone());
        let sink = Arc::new(Sink {
            disk: disk.clone(),
            told: Mutex::default(),
        });
        let defaults = FileTailLimits::default();
        let millis = |value: Option<u64>, default| value.map_or(default, Duration::from_millis);
        let tail_limits = FileTailLimits {
            chunk_bytes: limits.chunk_bytes.unwrap_or(defaults.chunk_bytes),
            final_chunks: limits.final_chunks.unwrap_or(defaults.final_chunks),
            final_wait: millis(limits.final_wait_ms, defaults.final_wait),
            search_delay: millis(limits.search_delay_ms, defaults.search_delay),
            search_max_delay: millis(limits.search_max_delay_ms, defaults.search_max_delay),
            ..defaults
        };
        let hook_defaults = HookWatcherLimits::default();
        let hook_limits = HookWatcherLimits {
            max_content_json_bytes: limits
                .max_content_json_bytes
                .unwrap_or(hook_defaults.max_content_json_bytes),
            ..hook_defaults
        };
        let world = Arc::new(Self {
            tail: FileTail::new(Arc::clone(&files), sink.clone(), tail_limits),
            hooks: HookWatcher::new(Arc::clone(&files), sink.clone(), hook_limits),
            patcher: Arc::new(JsonFilePatcher::new(files, 4242)),
            disk,
            sink,
            during: Mutex::default(),
            own: OnceLock::new(),
        });
        let own = Arc::downgrade(&world);
        world.own.set(own.clone()).unwrap();
        world.disk.on_call(move |call| {
            let world = own.upgrade().unwrap();
            let expected = {
                let mut during = world.during.lock().unwrap();
                let index = during.iter().position(|(expected, _)| expected == call);
                index.map(|index| during.remove(index).1)
            };
            for step in expected.unwrap_or_default() {
                world.run(step);
            }
        });
        world
    }

    fn tell_when_done(&self, work: impl Future<Output = Value> + Send + 'static) {
        let sink = Arc::clone(&self.sink);
        tokio::spawn(async move { sink.tell(&work.await) });
    }

    fn run(&self, step: Step) {
        match step {
            Step::Advance { .. } => unreachable!("time only passes between steps"),
            Step::During { call, path, steps } => {
                let mut during = self.during.lock().unwrap();
                during.push((format!("{call} {path}"), steps));
            }
            Step::Watch {
                session,
                files,
                searches,
            } => self.tail.watch(&session, &files, &searches).unwrap(),
            Step::Unwatch { session } => {
                let done = self.tail.unwatch(&session);
                let world = self.own.get().unwrap().upgrade().unwrap();
                self.tell_when_done(async move {
                    done.await;
                    json!({ "unwatched": session, "watching": world.tail.is_watching(&session) })
                });
            }
            Step::Sizes { session } => {
                let sizes = self.tail.sizes(&session);
                self.tell_when_done(async move { json!({ "sizes": sizes.await.sizes }) });
            }
            Step::Detach => self.tail.mark_detached(),
            Step::Resume { lost } => {
                let lost = lost.map(|Range { from, to }| StreamRange { from, to });
                self.tail.resume_detached(lost);
            }
            Step::Room { events } => self.sink.told.lock().unwrap().room = events,
            Step::Dispose => {
                self.tail.dispose();
                self.hooks.dispose();
            }
            Step::WatchHooks {
                session,
                directory,
                status_file,
            } => self
                .hooks
                .watch(&session, &directory, status_file.as_deref()),
            Step::UnwatchHooks { session } => {
                let done = self.hooks.unwatch(&session);
                let world = self.own.get().unwrap().upgrade().unwrap();
                self.tell_when_done(async move {
                    done.await;
                    json!({ "unwatchedHooks": session, "left": world.hooks.watched_count() })
                });
            }
            Step::Hold { held } => self.hooks.set_held(held),
            Step::Resend => self.hooks.resend_unclaimed(),
            Step::Patch { request } => {
                let patcher = Arc::clone(&self.patcher);
                self.tell_when_done(async move {
                    match patcher.patch(request).await {
                        Ok(patched) => json!({ "patched": patched }),
                        Err(RemoteError { message, .. }) => json!({ "failed": message }),
                    }
                });
            }
            Step::Disk(step) => self.disk.apply(&step),
        }
    }

    fn outcome(&self) -> Value {
        let mut told = std::mem::take(&mut self.sink.told.lock().unwrap().facts);
        // As in the recording: two sessions work side by side, in no order.
        told.sort_by_key(|fact| {
            let session = fact.pointer("/event/sessionId").and_then(Value::as_str);
            (fact["at"].as_u64(), session.unwrap_or_default().to_owned())
        });
        let left: Vec<Value> = self
            .disk
            .entries()
            .into_iter()
            .filter(|(_, entry)| entry.kind != FileKind::Link && entry.bytes().len() <= 1000)
            .map(|(path, entry)| {
                let text = String::from_utf8(entry.bytes()).unwrap();
                let is_file = entry.kind == FileKind::File;
                json!([path, is_file.then(|| format!("{:o} {text}", entry.mode))])
            })
            .collect();
        json!({ "told": told, "log": self.disk.log(), "left": left })
    }
}

async fn replay(fixture: &str) {
    for case in cases(fixture) {
        let world = World::new(&case.argument(0));
        for step in case.argument::<Vec<Step>>(1) {
            let passes = if let Step::Advance { ms } = step {
                ms
            } else {
                1
            };
            if !matches!(step, Step::Advance { .. }) {
                world.run(step);
            }
            // The paused clock moves only once nothing is left to do now.
            for _ in 0..passes {
                sleep(Duration::from_millis(1)).await;
            }
        }
        sleep(Duration::from_micros(1)).await;
        world.tail.dispose();
        world.hooks.dispose();
        case.assert_returns(&world.outcome());
    }
}

#[tokio::test(start_paused = true)]
async fn tails_files_as_the_original_does() {
    replay("tail-script").await;
}

#[tokio::test(start_paused = true)]
async fn relays_hook_records_as_the_original_does() {
    replay("hook-script").await;
}

#[tokio::test(start_paused = true)]
async fn patches_files_as_the_original_does() {
    replay("patch-script").await;
}

/// `patchJsonFile` counts a staged file only once it has something to write. The number is in the error's text. The
/// recorder's own process id is in the name too, so no recording can hold it.
#[tokio::test(start_paused = true)]
async fn a_patch_that_changes_nothing_takes_no_number() {
    let world = World::new(&serde_json::from_value(json!({})).unwrap());
    let set =
        |key: &str| json!({ "path": "/a.json", "ops": [{ "op": "set", "at": [key], "value": 1 }] });
    let staged = "/a.json.kangentic-4242-1.tmp";
    let steps = json!([
        { "do": "write", "path": "/a.json", "text": "{\"a\":1}" },
        { "do": "patch", "request": set("a") },
        { "do": "fail", "call": "writeFile", "path": staged, "code": "EACCES" },
        { "do": "patch", "request": set("b") },
    ]);
    for step in serde_json::from_value::<Vec<Step>>(steps).unwrap() {
        world.run(step);
        sleep(Duration::from_millis(5)).await;
    }
    let outcome = world.outcome();
    assert_eq!(outcome["told"][0]["patched"]["changed"], false);
    let failed = outcome["told"][1]["failed"].as_str().unwrap();
    assert!(failed.contains(staged), "{failed}");
}

#[tokio::test]
async fn refuses_a_search_that_is_no_pattern() {
    let world = World::new(&serde_json::from_value(json!({})).unwrap());
    let search: HostFileSearch = serde_json::from_value(
        json!({ "key": "a", "directory": "/a", "fileName": "(", "depth": 1 }),
    )
    .unwrap();
    let error = world.tail.watch("session-one", &[], &[search]).unwrap_err();
    assert_eq!(error.name, "SyntaxError");
    assert!(!world.tail.is_watching("session-one"));
    assert_eq!(
        world.tail.sizes("session-one").await.sizes,
        IndexMap::<String, u64>::new()
    );
}

/// A transcript that could not be sent to its end is named in the host's log, or nobody knows it is cut short.
#[tokio::test(start_paused = true)]
async fn a_file_left_half_sent_at_the_end_is_logged() {
    let log = kangentic_port_fixtures::Log::listen();
    let world = World::new(&serde_json::from_value(json!({ "finalWaitMs": 20 })).unwrap());
    world.disk.write_text("/home/dev/log", "0123456789");
    world.sink.told.lock().unwrap().room = Some(0);
    let file: WatchedFile =
        serde_json::from_value(json!({ "key": "transcript", "path": "/home/dev/log" })).unwrap();
    world.tail.watch("session-one", &[file], &[]).unwrap();
    world.tail.unwatch("session-one").await;
    log.assert_says(
        &["[file-tail] session-: stopped 10 bytes before the end of file transcript"],
        &[],
    );
}

/// A status line that cannot be read is not sent as an empty one, which would blank what the app shows.
#[tokio::test(start_paused = true)]
async fn a_status_file_that_cannot_be_read_is_not_sent() {
    let world = World::new(&serde_json::from_value(json!({})).unwrap());
    let status = "/home/dev/status.json";
    world.disk.write_text(status, "{}");
    world.disk.apply(&DiskStep::Fail {
        call: "readFile".to_owned(),
        path: status.to_owned(),
        code: "EACCES".to_owned(),
    });
    world
        .hooks
        .watch("session-one", "/home/dev/hooks", Some(status));
    sleep(Duration::from_secs(5)).await;
    assert_eq!(world.outcome()["told"], json!([]));
}

/// A version whose marker cannot be looked at may be the one a terminal runs, so nothing is listed or removed.
#[test]
fn a_version_whose_marker_cannot_be_looked_at_is_an_error() {
    let disk = MemoryFiles::new();
    disk.write_text("/host/1.0.0/.complete", "");
    disk.apply(&DiskStep::Fail {
        call: "stat".to_owned(),
        path: "/host/1.0.0/.complete".to_owned(),
        code: "EACCES".to_owned(),
    });
    let error = list_installed_versions(&disk, "/host").unwrap_err();
    assert!(error.has_code("EACCES"));
}

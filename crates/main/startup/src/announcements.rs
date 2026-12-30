//! The announcements of the project: asks for the feed every few hours, keeps what it said, and tells the page
//! (`announcements.ts`, `announcements-archive.ts`).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_config::config::atomic_write_json;
use kangentic_config::disk::Disk;
use kangentic_pop_out::MessageTarget;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_shared_domain::release::{
    ANNOUNCEMENT_ARCHIVE_CAP, ANNOUNCEMENTS_URL, AnnouncementTargetContext, append_to_archive,
    mark_archive_entry_read, parse_announcement, parse_announcements_feed,
    select_active_announcements,
};
use kangentic_shared_types::{
    Announcement, AnnouncementArchiveEntry, AnnouncementsChangedPayload, ipc,
};
use serde_json::{Value, json};

use crate::web::JsonAnswer;

const CHECK_INTERVAL: Duration = Duration::from_secs(4 * 60 * 60);
const INITIAL_DELAY: Duration = Duration::from_secs(10);
/// How long the feed may take.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// The variable that names another feed.
pub const ANNOUNCEMENTS_URL_VARIABLE: &str = "KANGENTIC_ANNOUNCEMENTS_URL";

/// The archive's file. Anything in it that is no entry is left out, and a file nobody can read is an empty archive.
struct Archive {
    disk: Arc<dyn Disk>,
    file: PathBuf,
}

fn parse_entry(raw: &Value) -> Option<AnnouncementArchiveEntry> {
    let entry = raw.as_object()?;
    let read_at = match entry.get("readAt") {
        None | Some(Value::Null) => None,
        Some(read_at) => Some(read_at.as_str()?).filter(|read_at| !read_at.is_empty()),
    };
    Some(AnnouncementArchiveEntry {
        announcement: parse_announcement(entry.get("announcement")?)?,
        first_seen_at: entry
            .get("firstSeenAt")?
            .as_str()
            .filter(|seen| !seen.is_empty())?
            .to_owned(),
        read_at: read_at.map(str::to_owned),
    })
}

impl Archive {
    /// `readAnnouncementArchive()`
    fn read(&self) -> Vec<AnnouncementArchiveEntry> {
        let content = self.disk.read(&self.file).unwrap_or_default();
        let parsed =
            serde_json::from_str::<Value>(&String::from_utf8_lossy(&content)).unwrap_or_default();
        let entries = parsed.as_array();
        entries
            .into_iter()
            .flatten()
            .filter_map(parse_entry)
            .collect()
    }

    /// `writeAnnouncementArchive(entries)`
    fn write(&self, entries: &[AnnouncementArchiveEntry]) {
        let folder = self.file.parent().unwrap_or(Path::new(""));
        let written = self
            .disk
            .create_folder(folder)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                atomic_write_json(&*self.disk, &self.file, &json!(entries))
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = written {
            tracing::info!("[ANNOUNCEMENTS] archive write skipped: {error}");
        }
    }
}

/// The world around the announcements.
pub trait AnnouncementsOutside {
    /// Asks for the feed, for at most [`FETCH_TIMEOUT`]. An error is a server nobody reached, or no JSON.
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, String>>;

    fn now(&self) -> Timestamp;

    fn time_zone(&self) -> TimeZone;
}

/// What does not change while the app runs.
#[derive(Debug, Clone)]
pub struct AnnouncementsSettings {
    pub archive_file: PathBuf,
    /// The value of [`ANNOUNCEMENTS_URL_VARIABLE`].
    pub url: Option<String>,
    pub app_version: String,
    /// As Node names it, such as `win32`.
    pub platform: String,
    /// `NODE_ENV` is `test`: the feed is never asked for.
    pub is_test: bool,
}

pub struct Announcements {
    this: Weak<Self>,
    settings: AnnouncementsSettings,
    archive: Archive,
    outside: Rc<dyn AnnouncementsOutside>,
    timers: Rc<Timers>,
    tasks: Rc<dyn Tasks>,
    window: RefCell<Option<Rc<dyn MessageTarget>>>,
    first_check: Cell<Option<TimerId>>,
    checks: Cell<Option<TimerId>>,
    /// What the last feed had for this app.
    active: RefCell<Vec<Announcement>>,
}

impl Announcements {
    #[must_use]
    pub fn new(
        settings: AnnouncementsSettings,
        disk: Arc<dyn Disk>,
        outside: Rc<dyn AnnouncementsOutside>,
        timers: Rc<Timers>,
        tasks: Rc<dyn Tasks>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            archive: Archive {
                disk,
                file: settings.archive_file.clone(),
            },
            settings,
            outside,
            timers,
            tasks,
            window: RefCell::default(),
            first_check: Cell::default(),
            checks: Cell::default(),
            active: RefCell::default(),
        })
    }

    /// `initAnnouncements(mainWindow)`, without its two messages, which are [`history`](Self::history) and
    /// [`mark_read`](Self::mark_read).
    pub fn init(&self, window: Rc<dyn MessageTarget>) {
        if self.settings.is_test {
            return;
        }
        self.window.replace(Some(window));
        let this = self.this.clone();
        let first_check = self.timers.after(INITIAL_DELAY, move || {
            let Some(announcements) = this.upgrade() else {
                return;
            };
            announcements.start_check();
            let checks = announcements.timers.every(CHECK_INTERVAL, move || {
                if let Some(announcements) = this.upgrade() {
                    announcements.start_check();
                }
            });
            announcements.checks.set(Some(checks));
        });
        self.first_check.set(Some(first_check));
    }

    fn start_check(&self) {
        if let Some(this) = self.this.upgrade() {
            self.tasks
                .spawn(Box::pin(async move { this.check().await }));
        }
    }

    /// `updateAnnouncementsWindow(mainWindow)`: the window was built anew.
    pub fn update_window(&self, window: Rc<dyn MessageTarget>) {
        self.window.replace(Some(window));
    }

    /// `stopAnnouncementTimers()`
    pub fn stop_timers(&self) {
        for timer in [self.first_check.take(), self.checks.take()]
            .into_iter()
            .flatten()
        {
            self.timers.clear(timer);
        }
    }

    /// `announcements:getHistory`
    #[must_use]
    pub fn history(&self) -> Vec<AnnouncementArchiveEntry> {
        self.archive.read()
    }

    /// `announcements:markRead`
    pub fn mark_read(&self, announcement_id: &str) {
        let mut entries = self.archive.read();
        if mark_archive_entry_read(&mut entries, announcement_id, self.outside.now()) {
            self.archive.write(&entries);
        }
    }

    /// `checkAnnouncements()`. A feed that says the same as the last one writes nothing, and neither does one nobody
    /// could read.
    pub async fn check(&self) {
        let url = self.settings.url.as_deref().unwrap_or(ANNOUNCEMENTS_URL);
        let feed = match self.outside.fetch(url).await {
            Ok(JsonAnswer::Json(feed)) => parse_announcements_feed(&feed),
            Ok(JsonAnswer::Status(status)) => {
                tracing::info!("[ANNOUNCEMENTS] fetch skipped: HTTP {status}");
                return;
            }
            Err(error) => {
                tracing::info!("[ANNOUNCEMENTS] fetch skipped: {error}");
                return;
            }
        };
        let Some(feed) = feed else {
            tracing::info!("[ANNOUNCEMENTS] fetch skipped: unusable feed");
            return;
        };
        let active = select_active_announcements(
            &feed,
            AnnouncementTargetContext {
                app_version: &self.settings.app_version,
                platform: &self.settings.platform,
                now: self.outside.now(),
                time_zone: &self.outside.time_zone(),
            },
        );
        if active == *self.active.borrow() {
            return;
        }
        self.active.replace(active.clone());
        let history = append_to_archive(
            &self.archive.read(),
            &active,
            self.outside.now(),
            ANNOUNCEMENT_ARCHIVE_CAP,
        );
        self.archive.write(&history);
        let window = self.window.borrow().clone();
        if let Some(window) = window.filter(|window| !window.is_destroyed()) {
            let payload = json!(AnnouncementsChangedPayload { history });
            window.send(ipc::ANNOUNCEMENTS_CHANGED, &[payload]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{ManualClock, NowTasks, QueuedTasks};
    use kangentic_config::disk::LocalDisk;
    use kangentic_port_fixtures::load;
    use tokio::sync::oneshot;

    struct Feeds {
        answer: RefCell<Result<JsonAnswer, String>>,
        asked: RefCell<Vec<String>>,
        clock: Rc<ManualClock>,
    }

    impl AnnouncementsOutside for Feeds {
        fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, String>> {
            self.asked.borrow_mut().push(url.to_owned());
            Box::pin(std::future::ready(self.answer.borrow().clone()))
        }

        fn now(&self) -> Timestamp {
            Timestamp::from_millisecond(self.clock.now()).unwrap()
        }

        fn time_zone(&self) -> TimeZone {
            TimeZone::UTC
        }
    }

    struct Window {
        name: &'static str,
        destroyed: Cell<bool>,
        sent: Rc<RefCell<Vec<Value>>>,
    }

    impl MessageTarget for Window {
        fn is_destroyed(&self) -> bool {
            self.destroyed.get()
        }

        fn send(&self, channel: &str, values: &[Value]) {
            self.sent
                .borrow_mut()
                .push(json!([self.name, channel, values]));
        }
    }

    /// Plays the steps of a recording, and compares after each what was asked, sent and kept.
    #[test]
    fn keeps_and_tells_what_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "announcements") {
            let folder = tempfile::tempdir().unwrap();
            let archive_file = folder.path().join("deep").join("announcements.json");
            let clock = ManualClock::at(1_785_000_000_000);
            let outside = Rc::new(Feeds {
                answer: RefCell::new(Err("no network".to_owned())),
                asked: RefCell::default(),
                clock: clock.clone(),
            });
            let timers = Rc::new(Timers::new(clock.clone()));
            let settings: Value = case.argument(0);
            let announcements = Announcements::new(
                AnnouncementsSettings {
                    archive_file: archive_file.clone(),
                    url: settings["url"].as_str().map(str::to_owned),
                    app_version: "0.74.0".to_owned(),
                    platform: "win32".to_owned(),
                    is_test: settings["isTest"] == true,
                },
                Arc::new(LocalDisk),
                outside.clone(),
                timers.clone(),
                Rc::new(NowTasks),
            );
            let sent = Rc::new(RefCell::default());
            let new_window = |name| {
                let (destroyed, sent) = (Cell::default(), Rc::clone(&sent));
                Rc::new(Window {
                    name,
                    destroyed,
                    sent,
                })
            };
            let mut window = new_window("first");
            let mut seen = Vec::new();
            for (action, value) in case.argument::<Vec<(String, Value)>>(1) {
                match action.as_str() {
                    "init" => announcements.init(window.clone()),
                    "window" => {
                        window = new_window("second");
                        announcements.update_window(window.clone());
                    }
                    "destroy" => window.destroyed.set(true),
                    "stop" => announcements.stop_timers(),
                    "read" => announcements.mark_read(value.as_str().unwrap()),
                    "file" => {
                        std::fs::create_dir_all(archive_file.parent().unwrap()).unwrap();
                        std::fs::write(&archive_file, value.as_str().unwrap()).unwrap();
                    }
                    "feed" => {
                        *outside.answer.borrow_mut() = Ok(JsonAnswer::Json(value));
                    }
                    "status" => {
                        let status = u16::try_from(value.as_u64().unwrap()).unwrap();
                        *outside.answer.borrow_mut() = Ok(JsonAnswer::Status(status));
                    }
                    "offline" => {
                        *outside.answer.borrow_mut() = Err("fetch failed".to_owned());
                    }
                    "pass" => clock.pass(&timers, value.as_u64().unwrap()),
                    other => panic!("the recording has a step {other}"),
                }
                seen.push(json!({
                    "asked": outside.asked.take(),
                    "sent": sent.take(),
                    "history": announcements.history(),
                    "file": std::fs::read_to_string(&archive_file).ok(),
                }));
            }
            case.assert_returns(&seen);
        }
    }

    /// Answers when the test says so.
    struct SlowFeed {
        answers: RefCell<Vec<oneshot::Receiver<JsonAnswer>>>,
        clock: Rc<ManualClock>,
    }

    impl AnnouncementsOutside for SlowFeed {
        fn fetch(&self, _: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, String>> {
            let answer = self.answers.borrow_mut().remove(0);
            Box::pin(async move { answer.await.map_err(|error| error.to_string()) })
        }

        fn now(&self) -> Timestamp {
            Timestamp::from_millisecond(self.clock.now()).unwrap()
        }

        fn time_zone(&self) -> TimeZone {
            TimeZone::UTC
        }
    }

    #[test]
    fn an_entry_read_while_the_feed_is_asked_for_stays_read() {
        let folder = tempfile::tempdir().unwrap();
        let clock = ManualClock::at(1_785_000_000_000);
        let ((first, first_answer), (second, second_answer)) =
            (oneshot::channel(), oneshot::channel());
        let tasks = Rc::new(QueuedTasks::default());
        let announcements = Announcements::new(
            AnnouncementsSettings {
                archive_file: folder.path().join("announcements.json"),
                url: None,
                app_version: "0.74.0".to_owned(),
                platform: "win32".to_owned(),
                is_test: false,
            },
            Arc::new(LocalDisk),
            Rc::new(SlowFeed {
                answers: RefCell::new(vec![first_answer, second_answer]),
                clock: clock.clone(),
            }),
            Rc::new(Timers::new(clock)),
            tasks.clone(),
        );
        let feed = |ids: &[&str]| {
            let entry = |id: &&str| json!({ "id": id, "title": id, "body": id });
            let entries: Vec<Value> = ids.iter().map(entry).collect();
            JsonAnswer::Json(json!({ "announcements": entries }))
        };
        announcements.start_check();
        tasks.run();
        assert!(first.send(feed(&["one"])).is_ok());
        tasks.run();
        announcements.start_check();
        tasks.run();
        announcements.mark_read("one");
        assert!(second.send(feed(&["one", "two"])).is_ok());
        tasks.run();
        let history = announcements.history();
        let is_read = |id: &str| {
            let entry = history.iter().find(|entry| entry.announcement.id == id);
            entry.unwrap().read_at.is_some()
        };
        assert!(is_read("one"));
        assert!(!is_read("two"));
    }

    #[test]
    fn an_archive_nobody_can_write_stops_nothing() {
        let folder = tempfile::tempdir().unwrap();
        // A file where the folder has to be.
        std::fs::write(folder.path().join("deep"), "").unwrap();
        let archive = Archive {
            disk: Arc::new(LocalDisk),
            file: folder.path().join("deep").join("announcements.json"),
        };
        archive.write(&[]);
        assert!(archive.read().is_empty());
    }

    #[test]
    fn a_first_check_that_waits_ends_with_the_announcements() {
        let folder = tempfile::tempdir().unwrap();
        let clock = ManualClock::at(1_785_000_000_000);
        let outside = Rc::new(Feeds {
            answer: RefCell::new(Err("no network".to_owned())),
            asked: RefCell::default(),
            clock: clock.clone(),
        });
        let timers = Rc::new(Timers::new(clock.clone()));
        let announcements = Announcements::new(
            AnnouncementsSettings {
                archive_file: folder.path().join("announcements.json"),
                url: None,
                app_version: "0.74.0".to_owned(),
                platform: "win32".to_owned(),
                is_test: false,
            },
            Arc::new(LocalDisk),
            outside.clone(),
            timers.clone(),
            Rc::new(NowTasks),
        );
        announcements.init(Rc::new(Window {
            name: "first",
            destroyed: Cell::default(),
            sent: Rc::default(),
        }));
        drop(announcements);
        // Far beyond the wait before the first check.
        clock.pass(&timers, 3_600_000);
        assert!(outside.asked.borrow().is_empty());
    }
}

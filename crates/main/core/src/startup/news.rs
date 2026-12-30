//! What the app hears from its makers: new versions with their notes, and announcements.

use std::any::Any;
use std::cell::OnceCell;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{Http, HttpRequest, fetch};
use kangentic_config::config::app_config;
use kangentic_config::disk::LocalDisk;
use kangentic_ipc_handlers::register_all::messages::caught;
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_startup::announcements::{
    ANNOUNCEMENTS_URL_VARIABLE, Announcements, AnnouncementsOutside, AnnouncementsSettings,
    FETCH_TIMEOUT,
};
use kangentic_startup::quit::QuitCause;
use kangentic_startup::running::updates::updater_deps;
use kangentic_startup::updater::{
    AgentActivitySource, RELEASE_HISTORY_HEADERS, UpdateEngine, UpdateEvent, Updater, UpdaterDeps,
    UpdaterOutside, UpdaterParts, UpdaterSettings,
};
use kangentic_startup::web::JsonAnswer;
use kangentic_transition_engine::spawn_progress::SpawnProgress;

use super::app_program::{DeskTasks, is_test};
use crate::desk::Desk;
use crate::git::NoUsage;
use crate::outside::Log;

/// The list of versions has no limit of its own in the original. `fetch` there gives up after this.
const RELEASES_TIMEOUT: Duration = Duration::from_secs(300);

/// See the module.
pub struct News {
    pub updater: Rc<Updater>,
    pub announcements: Rc<Announcements>,
}

/// What the news are read with.
pub struct NewsFrom {
    pub http: Arc<dyn Http>,
    pub off_main: Arc<OffMain>,
    pub quit_cause: Arc<QuitCause>,
    /// Only with agents, so only where `may_start.rs` lets them start.
    pub sessions: Option<Rc<SessionManager>>,
    pub starts: Rc<SpawnProgress>,
}

impl News {
    /// Nothing is asked before the program has a window.
    pub fn new(desk: &Desk, from: NewsFrom) -> Self {
        let NewsFrom {
            http,
            off_main,
            quit_cause,
            sessions,
            starts,
        } = from;
        let platform = Platform::current();
        let version = env!("CARGO_PKG_VERSION").to_owned();
        let executable = std::env::current_exe().unwrap_or_default();
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let configs = desk.configs.clone();
        let deps = match sessions {
            Some(sessions) => updater_deps(configs, || true, sessions, starts),
            // Without agents nothing waits, and nothing restarts by itself.
            None => UpdaterDeps {
                is_auto_update_enabled: Box::new(move || app_config(&configs.load()).auto_update),
                agents: Rc::new(NobodyWorks),
            },
        };
        let engine = Rc::new(NoFeed::default());
        let updater = Updater::new(
            UpdaterParts {
                settings: UpdaterSettings {
                    is_packaged: !cfg!(debug_assertions),
                    version: version.clone(),
                    platform,
                    resources_path: executable.parent().map(text).unwrap_or_default(),
                    executable: text(&executable),
                },
                engine: Rc::clone(&engine) as Rc<dyn UpdateEngine>,
                outside: Rc::new(Outside {
                    http: Arc::clone(&http),
                    off_main,
                }),
                timers: Rc::clone(&desk.timers),
                tasks: Rc::new(DeskTasks),
                quit_cause,
                usage: Arc::new(NoUsage),
                reports: Arc::new(Log),
            },
            Some(deps),
        );
        // The only updater there is.
        let _ = engine.0.set(Rc::downgrade(&updater));
        let announcements = Announcements::new(
            AnnouncementsSettings {
                archive_file: Path::new(desk.databases.paths().config_dir())
                    .join("announcements-archive.json"),
                url: std::env::var(ANNOUNCEMENTS_URL_VARIABLE).ok(),
                app_version: version,
                platform: platform.as_str().to_owned(),
                is_test: is_test(),
            },
            Arc::new(LocalDisk),
            Rc::new(Feed(http)),
            Rc::clone(&desk.timers),
            Rc::new(DeskTasks),
        );
        Self {
            updater,
            announcements,
        }
    }
}

/// The port has no feed of new versions, and its package names none, so the updater never begins to look. What looks
/// here all the same finds nothing.
#[derive(Default)]
struct NoFeed(OnceCell<Weak<Updater>>);

impl UpdateEngine for NoFeed {
    fn check_for_updates(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        if let Some(updater) = self.0.get().and_then(Weak::upgrade) {
            updater.on_event(UpdateEvent::Checking);
            updater.on_event(UpdateEvent::NotAvailable);
        }
        Box::pin(std::future::ready(Ok(())))
    }

    fn download_update(&self) -> LocalBoxFuture<'static, Result<(), String>> {
        Box::pin(std::future::ready(Err("there is no update".to_owned())))
    }

    fn set_installs_on_quit(&self, _installs: bool) {}

    fn quit_and_install(&self) {}
}

struct NobodyWorks;

impl AgentActivitySource for NobodyWorks {
    fn count_working(&self) -> usize {
        0
    }

    fn subscribe(&self, _on_change: Rc<dyn Fn()>) -> Box<dyn Any> {
        Box::new(())
    }
}

async fn ask(
    http: &dyn Http,
    request: HttpRequest,
    limit: Duration,
) -> Result<JsonAnswer, BoardError> {
    let answer = fetch(http, request, limit).await?;
    if answer.is_ok() {
        Ok(JsonAnswer::Json(answer.json()?))
    } else {
        Ok(JsonAnswer::Status(answer.status))
    }
}

struct Outside {
    http: Arc<dyn Http>,
    off_main: Arc<OffMain>,
}

impl UpdaterOutside for Outside {
    fn fetch_json(&self, url: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, Caught>> {
        let http = Arc::clone(&self.http);
        let request = RELEASE_HISTORY_HEADERS
            .iter()
            .fold(HttpRequest::get(url), |request, (name, value)| {
                request.header(name, *value)
            });
        Box::pin(async move {
            let answer = ask(&*http, request, RELEASES_TIMEOUT).await;
            answer.map_err(|error| caught(&error))
        })
    }

    fn run_program(
        &self,
        file: &'static str,
        arguments: Vec<String>,
        options: ExecOptions,
    ) -> LocalBoxFuture<'static, Result<ExecOutput, ExecError>> {
        let off_main = Arc::clone(&self.off_main);
        Box::pin(async move { off_main.exec_file_async(file, &arguments, options).await })
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn is_file(&self, path: &str) -> bool {
        Path::new(path).is_file()
    }

    fn folder_entries(&self, path: &str) -> Option<Vec<String>> {
        let entries = std::fs::read_dir(path).ok()?;
        let names =
            entries.map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()));
        names.collect()
    }

    fn read_text(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    /// Only asked on macOS, once there is a feed.
    fn can_write(&self, folder: &str) -> LocalBoxFuture<'static, bool> {
        let about = std::fs::metadata(folder);
        let can_write = about.is_ok_and(|about| !about.permissions().readonly());
        Box::pin(std::future::ready(can_write))
    }

    /// Somebody is always there, so an update never restarts the app by itself. It takes a feed to have one.
    fn idle_seconds(&self) -> f64 {
        0.0
    }
}

struct Feed(Arc<dyn Http>);

impl AnnouncementsOutside for Feed {
    fn fetch(&self, url: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, String>> {
        let (http, request) = (Arc::clone(&self.0), HttpRequest::get(url));
        Box::pin(async move {
            let answer = ask(&*http, request, FETCH_TIMEOUT).await;
            answer.map_err(|error| error.to_string())
        })
    }

    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn time_zone(&self) -> TimeZone {
        TimeZone::system()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_boards_shared::error::NetworkFailure;
    use kangentic_boards_shared::outside::HttpResponse;
    use kangentic_git_worktrees::only_git::{never_started, not_permitted};
    use kangentic_run_guard::RunGuard;
    use kangentic_shared_types::UpdatePhase;
    use serde_json::json;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;
    use tokio::time::Instant;

    use super::*;

    /// Has one answer for everybody, or none ever.
    struct Server {
        answer: Option<(u16, String)>,
        asked: Mutex<Vec<HttpRequest>>,
    }

    fn server(answer: Option<(u16, &str)>) -> Arc<Server> {
        Arc::new(Server {
            answer: answer.map(|(status, body)| (status, body.to_owned())),
            asked: Mutex::default(),
        })
    }

    #[async_trait]
    impl Http for Server {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
            self.asked.lock().unwrap().push(request);
            match &self.answer {
                Some((status, body)) => Ok(HttpResponse::whole(*status, Vec::new(), body.as_str())),
                None => std::future::pending().await,
            }
        }
    }

    /// Writes down what is to start, and starts nothing.
    #[derive(Default)]
    struct NoPrograms(Mutex<Vec<(String, Vec<String>, Option<String>)>>);

    impl Processes for NoPrograms {
        fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
            let asked = (command.to_owned(), args.to_vec(), options.cwd.clone());
            self.0.lock().unwrap().push(asked);
            never_started(not_permitted(command, &"this is a test"))
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            Err(SignalError::NotPermitted)
        }
    }

    fn off_main(programs: &Arc<NoPrograms>) -> Arc<OffMain> {
        let programs = Arc::clone(programs) as Arc<dyn Processes>;
        Arc::new(OffMain::new(programs, Platform::current(), None))
    }

    fn outside(server: &Arc<Server>) -> Outside {
        Outside {
            http: server.clone(),
            off_main: off_main(&Arc::default()),
        }
    }

    // runs-here: the server is a part of this test, and no program starts.
    #[tokio::test(start_paused = true)]
    async fn an_answer_is_json_or_a_status_and_a_silent_server_is_given_up() {
        let url = "https://example.com/list";
        for (status, body, expected) in [
            (200, "[1]", JsonAnswer::Json(json!([1]))),
            (403, "[1]", JsonAnswer::Status(403)),
            (500, "no JSON", JsonAnswer::Status(500)),
        ] {
            let server = server(Some((status, body)));
            let versions = outside(&server).fetch_json(url).await;
            assert_eq!(versions.unwrap(), expected);
            let feed = Feed(server.clone()).fetch(url).await;
            assert_eq!(feed.unwrap(), expected);
            let named = HttpRequest::get(url)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "Kangentic");
            // By `==` alone, because a request does not print its headers.
            assert!(*server.asked.lock().unwrap() == [named, HttpRequest::get(url)]);
        }
        let page = server(Some((200, "<html>")));
        let failed = outside(&page).fetch_json(url).await.unwrap_err();
        assert_eq!(failed.error().name.as_deref(), Some("SyntaxError"));
        assert!(Feed(page).fetch(url).await.is_err());

        let silent = server(None);
        let asked_at = Instant::now();
        let failed = outside(&silent).fetch_json(url).await.unwrap_err();
        assert_eq!(failed.error().name.as_deref(), Some("TimeoutError"));
        assert_eq!(asked_at.elapsed().as_secs(), 300);
        let asked_at = Instant::now();
        let failed = Feed(silent).fetch(url).await.unwrap_err();
        assert_eq!(failed, "The operation was aborted due to timeout");
        assert_eq!(asked_at.elapsed().as_secs(), 10);
    }

    // runs-here: what would start is only written down, and the files are in a temporary folder.
    #[tokio::test]
    async fn the_updater_sees_the_disk_and_starts_the_program_it_names() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("app-update.yml");
        std::fs::write(&file, "a line").unwrap();
        let text = |path: &Path| path.display().to_string();
        let (here, file, gone) = (
            text(folder.path()),
            text(&file),
            text(&folder.path().join("gone")),
        );
        let programs = Arc::<NoPrograms>::default();
        let outside = Outside {
            http: server(None),
            off_main: off_main(&programs),
        };
        for (path, exists, is_file) in [
            (&here, true, false),
            (&file, true, true),
            (&gone, false, false),
        ] {
            assert_eq!(outside.exists(path), exists, "{path}");
            assert_eq!(outside.is_file(path), is_file, "{path}");
            assert_eq!(outside.can_write(path).await, exists, "{path}");
        }
        let names = outside.folder_entries(&here).unwrap();
        assert_eq!(names, ["app-update.yml"]);
        assert_eq!(outside.folder_entries(&gone), None);
        assert_eq!(outside.read_text(&file).as_deref(), Some("a line"));
        assert_eq!(outside.read_text(&gone), None);

        let may_write = std::fs::metadata(&file).unwrap().permissions();
        let mut only_read = may_write.clone();
        only_read.set_readonly(true);
        std::fs::set_permissions(&file, only_read).unwrap();
        assert!(!outside.can_write(&file).await);
        // Else Windows would keep the file.
        std::fs::set_permissions(&file, may_write).unwrap();

        let options = ExecOptions {
            cwd: Some(here.clone()),
            ..ExecOptions::default()
        };
        let arguments = vec!["-n".to_owned(), "true".to_owned()];
        let ran = outside.run_program("sudo", arguments.clone(), options);
        let Err(ExecError::Failed(failed)) = ran.await else {
            panic!("nothing starts here");
        };
        assert_eq!(failed.code.as_deref(), Some("EPERM"));
        let asked = programs.0.lock().unwrap();
        assert_eq!(*asked, [("sudo".to_owned(), arguments, Some(here))]);
    }

    fn news(desk: &Desk, server: &Arc<Server>) -> News {
        let nobody_hears = Rc::new(|_: &str, _: Option<&str>| {});
        News::new(
            desk,
            NewsFrom {
                http: server.clone(),
                off_main: off_main(&Arc::default()),
                quit_cause: Arc::default(),
                sessions: None,
                starts: SpawnProgress::new(Rc::clone(&desk.timers), nobody_hears),
            },
        )
    }

    // runs-here: the server is a part of this test, and the data is in a temporary folder.
    #[tokio::test]
    async fn the_versions_and_the_announcements_come_from_the_makers_pages() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
        let asks = async {
            let desk = Desk::new(&guard, Handle::current(), timers).unwrap();

            let released = json!([{
                "tag_name": "v0.70.0", "published_at": "2026-01-02T00:00:00Z", "body": "Notes",
            }]);
            let releases = server(Some((200, &released.to_string())));
            let updater = news(&desk, &releases).updater;
            let history = json!(updater.release_history().await);
            let entry = json!({ "version": "0.70.0", "publishedAt": "2026-01-02T00:00:00Z", "body": "Notes" });
            assert_eq!(history, json!({ "ok": true, "releases": [entry] }));
            let url = "https://api.github.com/repos/kangentic/kangentic/releases?per_page=20";
            assert_eq!(releases.asked.lock().unwrap()[0].url, url);
            let refused = news(&desk, &server(Some((403, "{}")))).updater;
            let history = json!(refused.release_history().await);
            assert_eq!(history, json!({ "ok": false }));

            let feed = json!({ "announcements": [
                { "id": "now", "title": "Hello", "body": "It is for everybody" },
                { "id": "later", "title": "Hello", "body": "New", "minVersion": "999.0.0" },
                { "id": "elsewhere", "title": "Hello", "body": "Nobody's", "platforms": [] },
                { "id": "over", "title": "Hello", "body": "Old", "expiresAt": "2020-01-01T00:00:00Z" },
            ] });
            let feed = server(Some((200, &feed.to_string())));
            let announcements = news(&desk, &feed).announcements;
            announcements.check().await;
            let url =
                "https://raw.githubusercontent.com/Kangentic/kangentic/main/announcements.json";
            assert_eq!(feed.asked.lock().unwrap()[0].url, url);
            let told = || -> Vec<(String, bool)> {
                let history = announcements.history().into_iter();
                history
                    .map(|entry| (entry.announcement.id, entry.read_at.is_some()))
                    .collect()
            };
            assert_eq!(told(), [("now".to_owned(), false)]);
            announcements.mark_read("now");
            assert_eq!(told(), [("now".to_owned(), true)]);
            let kept = desk.databases.paths().config_dir();
            assert!(kept.join("announcements-archive.json").is_file());
        };
        LocalSet::new().run_until(asks).await;
    }

    // runs-here: nothing is asked for, and the data is in a temporary folder.
    #[tokio::test]
    async fn without_a_feed_the_app_is_up_to_date_and_nothing_is_loaded() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let timers = Rc::new(Timers::new(Rc::new(SystemClock::default())));
        let asks = async {
            let desk = Desk::new(&guard, Handle::current(), timers).unwrap();
            let server = server(None);
            let updater = news(&desk, &server).updater;
            let engine = NoFeed::default();
            engine.check_for_updates().await.unwrap();
            assert_eq!(updater.status().phase, UpdatePhase::Idle);
            assert!(engine.0.set(Rc::downgrade(&updater)).is_ok());
            engine.check_for_updates().await.unwrap();
            assert_eq!(updater.status().phase, UpdatePhase::UpToDate);
            let loaded = engine.download_update().await;
            assert_eq!(loaded.unwrap_err(), "there is no update");
            assert!(server.asked.lock().unwrap().is_empty());
        };
        LocalSet::new().run_until(asks).await;
    }
}

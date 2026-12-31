//! Where the app hears from its makers: what the updater and the announcements ask of the network and of this computer.

use std::any::Any;
use std::cell::OnceCell;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecOptions, ExecOutput};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{Http, HttpRequest, fetch};
use kangentic_ipc_handlers::register_all::messages::caught;

use crate::announcements::{AnnouncementsOutside, FETCH_TIMEOUT};
use crate::updater::{
    AgentActivitySource, RELEASE_HISTORY_HEADERS, UpdateEngine, UpdateEvent, Updater,
    UpdaterOutside,
};
use crate::web::JsonAnswer;

/// The list of versions has no limit of its own in the original. `fetch` there gives up after this.
const RELEASES_TIMEOUT: Duration = Duration::from_secs(300);

/// The port has no feed of new versions, and its package names none, so the updater never begins to look. What looks
/// here all the same finds nothing.
#[derive(Default)]
pub struct NoFeed(OnceCell<Weak<Updater>>);

impl NoFeed {
    /// Who hears what is found. The app has one updater, so a second one is not taken.
    pub fn tells(&self, updater: &Rc<Updater>) {
        // The first one stays.
        let _ = self.0.set(Rc::downgrade(updater));
    }
}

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

/// The agents of an app that starts none, so nothing waits for them.
pub struct NobodyWorks;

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

/// The network, the disk and the programs of this computer, for the updater.
pub struct Outside {
    pub http: Arc<dyn Http>,
    pub off_main: Arc<OffMain>,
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

/// The network and the clock, for the announcements.
pub struct Feed(pub Arc<dyn Http>);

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
    use kangentic_activity_tracking::Timers;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::process::{
        Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
    };
    use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
    use kangentic_analytics::analytics::umami::UmamiProps;
    use kangentic_analytics::analytics::usage::UsageEvents;
    use kangentic_boards_shared::error::NetworkFailure;
    use kangentic_boards_shared::outside::HttpResponse;
    use kangentic_git_worktrees::only_git::{never_started, not_permitted};
    use kangentic_shared_types::UpdatePhase;
    use serde_json::json;
    use tokio::time::Instant;

    use super::*;
    use crate::testing::{ManualClock, NowTasks};
    use crate::updater::{UpdaterParts, UpdaterSettings};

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
    struct NoPrograms(Mutex<Vec<Started>>);

    /// The program, its arguments and its folder.
    type Started = (String, Vec<String>, Option<String>);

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

    struct NobodyHears;

    impl UsageEvents for NobodyHears {
        fn track_event(&self, _: &str, _: Option<UmamiProps>) {}

        fn client_id(&self) -> Option<String> {
            None
        }
    }

    impl ErrorReports for NobodyHears {
        fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
            false
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    // runs-here: nothing is asked for, and no program starts.
    #[tokio::test]
    async fn without_a_feed_the_app_is_up_to_date_and_nothing_is_loaded() {
        let server = server(None);
        let engine = Rc::new(NoFeed::default());
        let parts = UpdaterParts {
            settings: UpdaterSettings {
                is_packaged: false,
                version: "0.74.0".to_owned(),
                platform: Platform::current(),
                resources_path: String::new(),
                executable: String::new(),
            },
            engine: engine.clone(),
            outside: Rc::new(outside(&server)),
            timers: Rc::new(Timers::new(ManualClock::at(0))),
            tasks: Rc::new(NowTasks),
            quit_cause: Arc::default(),
            usage: Arc::new(NobodyHears),
            reports: Arc::new(NobodyHears),
        };
        let updater = Updater::new(parts, None);
        engine.check_for_updates().await.unwrap();
        assert_eq!(updater.status().phase, UpdatePhase::Idle);
        engine.tells(&updater);
        engine.check_for_updates().await.unwrap();
        assert_eq!(updater.status().phase, UpdatePhase::UpToDate);
        let loaded = engine.download_update().await;
        assert_eq!(loaded.unwrap_err(), "there is no update");
        assert!(server.asked.lock().unwrap().is_empty());
        assert_eq!(NobodyWorks.count_working(), 0);
    }
}

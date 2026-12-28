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
use super::desk::Desk;
use super::git::NoUsage;
use super::outside::Log;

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

//! What the app hears from its makers: new versions with their notes, and announcements.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_boards_shared::outside::Http;
use kangentic_config::config::app_config;
use kangentic_config::disk::LocalDisk;
use kangentic_program::place::original_program;
use kangentic_program::{identity, shipped};
use kangentic_pty_sessions::manager::SessionManager;
use kangentic_startup::announcements::{
    ANNOUNCEMENTS_URL_VARIABLE, Announcements, AnnouncementsSettings,
};
use kangentic_startup::news::{Feed, NobodyWorks, Outside};
use kangentic_startup::quit::QuitCause;
use kangentic_startup::running::updates::updater_deps;
use kangentic_startup::updater::{
    UpdateEngine, Updater, UpdaterDeps, UpdaterParts, UpdaterSettings,
};
use kangentic_transition_engine::spawn_progress::SpawnProgress;
use kangentic_updates::net::SystemNet;
use kangentic_updates::{Engine, EngineParts, Here, InstallPrograms};

use super::app_program::{DeskTasks, is_test};
use crate::desk::Desk;
use crate::git::NoUsage;
use crate::outside::Log;

/// See the module.
pub struct News {
    pub updater: Rc<Updater>,
    pub engine: Rc<Engine>,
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
        let executable = original_program().unwrap_or_default();
        let resources = shipped::folder(&executable, std::env::consts::OS);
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
        let engine = Engine::new(EngineParts {
            here: Here {
                version: version.clone(),
                system: platform,
                processor: kangentic_updates::processor(),
                kernel: kangentic_updates::kernel_version(),
                program: executable.clone(),
                resources: resources.clone(),
                caches: caches_folder(|name| std::env::var_os(name).map(PathBuf::from)),
                title: identity::TITLE.to_owned(),
            },
            net: Arc::new(SystemNet),
            programs: Arc::new(InstallPrograms),
            runtime: desk.runtime.clone(),
            tasks: Rc::new(DeskTasks),
        });
        let updater = Updater::new(
            UpdaterParts {
                settings: UpdaterSettings {
                    is_packaged: !cfg!(debug_assertions),
                    version: version.clone(),
                    platform,
                    resources_path: text(&resources),
                    executable: text(&executable),
                    apple_team: identity::APPLE_TEAM,
                },
                engine: Rc::clone(&engine) as Rc<dyn UpdateEngine>,
                outside: Rc::new(Outside {
                    http: Arc::clone(&http),
                    off_main,
                    can_write: kangentic_updates::can_write,
                    idle_seconds: kangentic_updates::idle_seconds,
                }),
                timers: Rc::clone(&desk.timers),
                tasks: Rc::new(DeskTasks),
                quit_cause,
                usage: Arc::new(NoUsage),
                reports: Arc::new(Log),
            },
            Some(deps),
        );
        let hears = Rc::downgrade(&updater);
        engine.tells(Rc::new(move |event| {
            if let Some(updater) = hears.upgrade() {
                updater.on_event(event);
            }
        }));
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
            engine,
            announcements,
        }
    }
}

/// Where this user's programs keep what they can make or fetch again.
fn caches_folder(variable: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let folder = |name| variable(name).filter(|folder| folder.is_absolute());
    if cfg!(windows) {
        folder("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        folder("HOME").map(|home| home.join("Library").join("Caches"))
    } else {
        folder("XDG_CACHE_HOME").or_else(|| folder("HOME").map(|home| home.join(".cache")))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_agent_common::process::SystemProcesses;
    use kangentic_boards_shared::error::NetworkFailure;
    use kangentic_boards_shared::outside::{HttpRequest, HttpResponse};
    use kangentic_run_guard::RunGuard;
    use serde_json::json;
    use tokio::runtime::Handle;
    use tokio::task::LocalSet;

    use super::*;

    /// Has one answer for everybody.
    struct Server {
        answer: (u16, String),
        asked: Mutex<Vec<String>>,
    }

    fn server(status: u16, body: String) -> Arc<Server> {
        Arc::new(Server {
            answer: (status, body),
            asked: Mutex::default(),
        })
    }

    #[async_trait]
    impl Http for Server {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
            self.asked.lock().unwrap().push(request.url);
            let (status, body) = &self.answer;
            Ok(HttpResponse::whole(*status, Vec::new(), body.as_str()))
        }
    }

    fn news(desk: &Desk, server: &Arc<Server>) -> News {
        let nobody_hears = Rc::new(|_: &str, _: Option<&str>| {});
        // Neither the versions nor the announcements start a program.
        let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::current(), None);
        News::new(
            desk,
            NewsFrom {
                http: server.clone(),
                off_main: Arc::new(off_main),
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
            let releases = server(200, released.to_string());
            let updater = news(&desk, &releases).updater;
            let history = json!(updater.release_history().await);
            let entry = json!({ "version": "0.70.0", "publishedAt": "2026-01-02T00:00:00Z", "body": "Notes" });
            assert_eq!(history, json!({ "ok": true, "releases": [entry] }));
            let url = "https://api.github.com/repos/kangentic/kangentic/releases?per_page=20";
            assert_eq!(releases.asked.lock().unwrap()[0], url);
            let refused = news(&desk, &server(403, "{}".to_owned())).updater;
            let history = json!(refused.release_history().await);
            assert_eq!(history, json!({ "ok": false }));

            let feed = json!({ "announcements": [
                { "id": "now", "title": "Hello", "body": "It is for everybody" },
                { "id": "later", "title": "Hello", "body": "New", "minVersion": "999.0.0" },
                { "id": "elsewhere", "title": "Hello", "body": "Nobody's", "platforms": [] },
                { "id": "over", "title": "Hello", "body": "Old", "expiresAt": "2020-01-01T00:00:00Z" },
            ] });
            let feed = server(200, feed.to_string());
            let announcements = news(&desk, &feed).announcements;
            announcements.check().await;
            let url =
                "https://raw.githubusercontent.com/Kangentic/kangentic/main/announcements.json";
            assert_eq!(feed.asked.lock().unwrap()[0], url);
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

    /// The download of an update that began before this app came lies there too.
    #[test]
    fn what_can_be_fetched_again_lies_in_the_folder_the_system_has_for_it() {
        let home = std::env::temp_dir();
        let only = |known: &'static str| {
            let home = home.clone();
            move |name: &str| (name == known).then(|| home.clone())
        };
        if cfg!(windows) {
            assert_eq!(caches_folder(only("LOCALAPPDATA")), Some(home.clone()));
        } else if cfg!(target_os = "macos") {
            let caches = home.join("Library").join("Caches");
            assert_eq!(caches_folder(only("HOME")), Some(caches));
        } else {
            assert_eq!(caches_folder(only("HOME")), Some(home.join(".cache")));
            assert_eq!(caches_folder(only("XDG_CACHE_HOME")), Some(home.clone()));
        }
        assert_eq!(caches_folder(|_| Some(PathBuf::from("caches"))), None);
        assert_eq!(caches_folder(|_| None), None);
    }
}

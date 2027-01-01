//! What the app hears from its makers: new versions with their notes, and announcements.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_boards_shared::outside::Http;
use kangentic_config::disk::LocalDisk;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_startup::announcements::{
    ANNOUNCEMENTS_URL_VARIABLE, Announcements, AnnouncementsSettings,
};
use kangentic_startup::news::{Feed, Outside};
use kangentic_startup::quit::QuitCause;
use kangentic_startup::updater::{
    HomeUpdates, InstallRecord, UpdateEngine, Updater, UpdaterDeps, UpdaterParts, UpdaterSettings,
};
use tokio::runtime::Handle;

use crate::engine::{Engine, EngineParts, Here};
use crate::home::install::{HomeInstall, HomeOfUpdater};
use crate::net::SystemNet;
use crate::system::{InstallPrograms, can_write, kernel_version, processor};

/// See the module.
pub struct News {
    pub updater: Rc<Updater>,
    pub engine: Rc<Engine>,
    pub announcements: Rc<Announcements>,
}

/// The program that an update replaces.
pub struct ThisProgram {
    pub executable: PathBuf,
    /// What the package brought beside it.
    pub resources: PathBuf,
    /// What a question of the system calls it.
    pub title: &'static str,
    /// The team that signs it on macOS.
    pub apple_team: &'static str,
}

impl ThisProgram {
    pub(crate) fn here(&self) -> Here {
        let platform = Platform::current();
        Here {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            system: platform,
            processor: processor(),
            kernel: kernel_version(),
            program: self.executable.clone(),
            resources: self.resources.clone(),
            caches: caches_folder(platform, |name| std::env::var_os(name).map(PathBuf::from)),
            title: self.title.to_owned(),
            package: None,
        }
    }
}

/// What the news are read with.
pub struct NewsParts {
    pub program: ThisProgram,
    pub http: Arc<dyn Http>,
    pub off_main: Arc<OffMain>,
    pub quit_cause: Arc<QuitCause>,
    /// The setting, and the agents that an update waits for.
    pub deps: UpdaterDeps,
    pub runtime: Handle,
    pub timers: Rc<Timers>,
    pub tasks: Rc<dyn Tasks>,
    pub usage: Arc<dyn UsageEvents>,
    pub reports: Arc<dyn ErrorReports>,
    /// What this computer knows of its installs.
    pub record: Rc<dyn InstallRecord>,
    /// The versions in the home folder of a Linux user.
    pub home: Option<Arc<HomeInstall>>,
    /// The app's data folder.
    pub data: PathBuf,
    /// A test plays the app, so nobody asks for announcements by himself.
    pub is_test: bool,
}

impl News {
    /// Nothing is asked before the program has a window.
    #[must_use]
    pub fn new(parts: NewsParts) -> Self {
        let platform = Platform::current();
        let version = env!("CARGO_PKG_VERSION").to_owned();
        let program = parts.program;
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let home = parts.home.map(|home| {
            let runtime = parts.runtime.clone();
            Rc::new(HomeOfUpdater { home, runtime }) as Rc<dyn HomeUpdates>
        });
        let engine = Engine::new(EngineParts {
            here: program.here(),
            net: Arc::new(SystemNet),
            programs: Arc::new(InstallPrograms),
            runtime: parts.runtime,
            tasks: Rc::clone(&parts.tasks),
        });
        let updater = Updater::new(
            UpdaterParts {
                settings: UpdaterSettings {
                    is_packaged: !cfg!(debug_assertions),
                    version: version.clone(),
                    platform,
                    resources_path: text(&program.resources),
                    executable: text(&program.executable),
                    apple_team: program.apple_team,
                },
                engine: Rc::clone(&engine) as Rc<dyn UpdateEngine>,
                outside: Rc::new(Outside {
                    http: Arc::clone(&parts.http),
                    off_main: parts.off_main,
                    can_write,
                }),
                record: parts.record,
                home,
                timers: Rc::clone(&parts.timers),
                tasks: Rc::clone(&parts.tasks),
                quit_cause: parts.quit_cause,
                usage: parts.usage,
                reports: parts.reports,
            },
            Some(parts.deps),
        );
        let hears = Rc::downgrade(&updater);
        engine.tells(Rc::new(move |event| {
            if let Some(updater) = hears.upgrade() {
                updater.on_event(event);
            }
        }));
        let announcements = Announcements::new(
            AnnouncementsSettings {
                archive_file: parts.data.join("announcements-archive.json"),
                url: std::env::var(ANNOUNCEMENTS_URL_VARIABLE).ok(),
                app_version: version,
                platform: platform.as_str().to_owned(),
                is_test: parts.is_test,
            },
            Arc::new(LocalDisk),
            Rc::new(Feed(parts.http)),
            parts.timers,
            parts.tasks,
        );
        Self {
            updater,
            engine,
            announcements,
        }
    }
}

/// Where this user's programs keep what they can make or fetch again.
fn caches_folder(system: Platform, variable: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let folder = |name| variable(name).filter(|folder| folder.is_absolute());
    let home = || folder("HOME");
    match system {
        Platform::Windows => folder("LOCALAPPDATA")
            .or_else(|| Some(folder("USERPROFILE")?.join("AppData").join("Local"))),
        Platform::MacOs => home().map(|home| home.join("Library").join("Caches")),
        Platform::Linux => folder("XDG_CACHE_HOME").or_else(|| Some(home()?.join(".cache"))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use kangentic_activity_tracking::SystemClock;
    use kangentic_agent_common::process::SystemProcesses;
    use kangentic_analytics::analytics::caught::Caught;
    use kangentic_analytics::analytics::handled_report::ReportDetails;
    use kangentic_analytics::analytics::umami::UmamiProps;
    use kangentic_boards_shared::error::NetworkFailure;
    use kangentic_boards_shared::outside::{HttpRequest, HttpResponse};
    use kangentic_pty_lifecycle::main_thread::TokioTasks;
    use kangentic_shared_types::UpdatePhase;
    use kangentic_startup::news::NobodyWorks;
    use kangentic_startup::updater::UpdateInstallRecord;
    use serde_json::json;
    use tokio::task::LocalSet;

    use super::*;

    /// Counts nothing and reports nothing.
    struct Nobody;

    impl UsageEvents for Nobody {
        fn track_event(&self, _: &str, _: Option<UmamiProps>) {}

        fn client_id(&self) -> Option<String> {
            None
        }
    }

    impl ErrorReports for Nobody {
        fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
            false
        }

        fn is_shutting_down(&self) -> bool {
            false
        }
    }

    impl InstallRecord for Nobody {
        fn patch(&self, _: &UpdateInstallRecord) -> bool {
            true
        }
    }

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

    fn news(data: &Path, server: &Arc<Server>) -> News {
        // Neither the versions nor the announcements start a program.
        let off_main = OffMain::new(Arc::new(SystemProcesses), Platform::current(), None);
        News::new(NewsParts {
            program: ThisProgram {
                executable: data.join("app"),
                resources: data.to_owned(),
                title: "App",
                apple_team: "",
            },
            http: server.clone(),
            off_main: Arc::new(off_main),
            quit_cause: Arc::default(),
            deps: UpdaterDeps {
                is_auto_update_enabled: Box::new(|| true),
                agents: Rc::new(NobodyWorks),
            },
            runtime: Handle::current(),
            timers: Rc::new(Timers::new(Rc::new(SystemClock::default()))),
            tasks: Rc::new(TokioTasks),
            usage: Arc::new(Nobody),
            reports: Arc::new(Nobody),
            record: Rc::new(Nobody),
            home: None,
            data: data.to_owned(),
            is_test: true,
        })
    }

    // runs-here: the server is a part of this test, and the data is in a temporary folder.
    #[tokio::test]
    async fn the_versions_and_the_announcements_come_from_the_makers_pages() {
        let folder = tempfile::tempdir().unwrap();
        let asks = async {
            let released = json!([{
                "tag_name": "v0.70.0", "published_at": "2026-01-02T00:00:00Z", "body": "Notes",
            }]);
            let releases = server(200, released.to_string());
            let updater = news(folder.path(), &releases).updater;
            let history = json!(updater.release_history().await);
            let entry = json!({ "version": "0.70.0", "publishedAt": "2026-01-02T00:00:00Z", "body": "Notes" });
            assert_eq!(history, json!({ "ok": true, "releases": [entry] }));
            let url = "https://api.github.com/repos/kangentic/kangentic/releases?per_page=20";
            assert_eq!(releases.asked.lock().unwrap()[0], url);
            // The updater hears what the engine says: this program is no package, so it has no feed.
            let own = news(folder.path(), &releases);
            let looked = own.engine.check_for_updates().await.unwrap_err();
            assert!(looked.starts_with("Cannot read app-update.yml"), "{looked}");
            assert_eq!(own.updater.status().phase, UpdatePhase::Checking);
            let refused = news(folder.path(), &server(403, "{}".to_owned())).updater;
            let history = json!(refused.release_history().await);
            assert_eq!(history, json!({ "ok": false }));

            let feed = json!({ "announcements": [
                { "id": "now", "title": "Hello", "body": "It is for everybody" },
                { "id": "later", "title": "Hello", "body": "New", "minVersion": "999.0.0" },
                { "id": "elsewhere", "title": "Hello", "body": "Nobody's", "platforms": [] },
                { "id": "over", "title": "Hello", "body": "Old", "expiresAt": "2020-01-01T00:00:00Z" },
            ] });
            let feed = server(200, feed.to_string());
            let announcements = news(folder.path(), &feed).announcements;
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
            assert!(folder.path().join("announcements-archive.json").is_file());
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
        let library = home.join("Library").join("Caches");
        for (system, variable, caches) in [
            (Platform::Windows, "LOCALAPPDATA", home.clone()),
            (
                Platform::Windows,
                "USERPROFILE",
                home.join("AppData").join("Local"),
            ),
            (Platform::MacOs, "HOME", library),
            (Platform::Linux, "HOME", home.join(".cache")),
            (Platform::Linux, "XDG_CACHE_HOME", home.clone()),
        ] {
            assert_eq!(caches_folder(system, only(variable)), Some(caches));
            let relative = |_: &str| Some(PathBuf::from("caches"));
            assert_eq!(caches_folder(system, relative), None);
            assert_eq!(caches_folder(system, |_| None), None);
        }
    }
}

//! `updater.ts`: checks for a new version, downloads it, and restarts into it when no agent works.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_activity_tracking::{TimerId, Timers};
use kangentic_agent_common::Platform;
use kangentic_agent_common::utility_process::off_main_exec::{
    ExecError, ExecFailureKind, ExecOptions, ExecOutput, exec_run_failure_of,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::client::sanitize_error_message;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports, ReportDetails, ReportLevel, first_frame_of,
};
use kangentic_analytics::analytics::umami::PropValue;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_error_reporting::handled_error_copy::{error_code_of, error_name_of};
use kangentic_i18n::t;
use kangentic_pop_out::MessageTarget;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_shared_domain::js;
use kangentic_shared_domain::release::{RELEASES_PAGE_URL, release_page_url};
use kangentic_shared_types::{
    Number, ReleaseHistoryResult, UpdateBlockedInfo, UpdateInstallAnswer, UpdatePhase,
    UpdateStatus, ipc,
};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::errors::{
    SIGNATURE_REQUIREMENT_FINGERPRINT, has_transient_network_cause,
    is_authorization_canceled_error, is_authorization_refused_error, is_elevation_denied_error,
    is_no_space_error, is_package_manager_missing_error, is_prerelease_with_no_matching_release,
    is_read_only_volume_error, is_resource_unavailable_error, is_signature_requirement_error,
    is_sudo_fallback_failure, is_transient_updater_error, signature_requirement_report,
    strip_url_queries, without_url_queries,
};
use super::home_updates::{HomeUpdates, Unpacked};
use super::install_record::{InstallRecord, UpdateInstallRecord, UpdateTrigger, UpdateTriggerWord};
use super::linux_command::{has_system_command, linux_install_command};
use super::mac_signing::{
    RunningAppSigning, bundle_path_from_executable, read_running_app_signing,
};
use super::release_history::{RawReleaseNotes, ReleaseHistory, Releases, normalize_release_notes};
use super::restart_waiter::{AgentActivitySource, RestartWaiter, WaiterEvents};
use super::setting::AutoUpdateSetting;
use crate::quit::{QuitBy, QuitCause};
use crate::web::JsonAnswer;

pub const CHECK_INTERVAL: Duration = Duration::from_secs(15 * 60);
const INITIAL_DELAY: Duration = Duration::from_secs(5);
const RETRY_DELAY: Duration = Duration::from_secs(30);
/// A check the app thought of itself is left out this soon after another.
pub const CHECK_DEDUPE_MS: f64 = 60_000.0;
const SUDO_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PACMAN_LOCAL_DATABASE: &str = "/var/lib/pacman/local";
/// After so many unpacks that were cut off a version goes to the package manager.
const UNPACK_TRY_LIMIT: u32 = 3;
/// The codes of a computer that is short of something for the moment.
const PASSING_UNPACK_CODES: [&str; 4] = ["EAGAIN", "EMFILE", "ENFILE", "ENOMEM"];

/// What the engine tells the updater.
#[derive(Debug, Clone)]
pub enum UpdateEvent {
    /// `checking-for-update`
    Checking,
    /// `update-not-available`
    NotAvailable,
    /// `update-available`
    Available {
        version: String,
        release_notes: Option<RawReleaseNotes>,
        release_date: Option<String>,
    },
    /// `update-downloaded`
    Downloaded {
        version: String,
        file: Option<String>,
        release_notes: Option<RawReleaseNotes>,
        release_date: Option<String>,
    },
    /// `update-downloaded` of the system's own updater, which only macOS has: it unpacked the download.
    Unpacked,
    /// `error`. The engine tells of one before the call that met it fails.
    Error(Caught),
}

/// The library that finds, downloads and installs an update: `electron-updater` in the original. It hands its events
/// to [`Updater::on_event`], and what it logs goes through [`engine_log_line`](super::engine_log_line).
///
/// It downloads nothing by itself (`autoDownload` is off), and on macOS it always downloads the whole file.
pub trait UpdateEngine {
    /// `checkForUpdates()`. It starts within this call. The error was an event before.
    fn check_for_updates(&self) -> LocalBoxFuture<'static, Result<(), String>>;

    /// `downloadUpdate()`, in the same way.
    fn download_update(&self) -> LocalBoxFuture<'static, Result<(), String>>;

    /// `autoInstallOnAppQuit`. The engine asks for it once more right after it told of a download.
    fn set_installs_on_quit(&self, installs: bool);

    /// `quitAndInstall(true, true)`: quits the app, installs without a window and starts the new version.
    fn quit_and_install(&self);

    /// Linux, where the package can start versions from the home folder: whether this run downloads the deb, which is unpacked
    /// there. Else it is the rpm for the package manager.
    fn download_for_home(&self, is_for_home: bool);

    /// `app.relaunch()` and `app.quit()`: ends the app and opens it again through the installed package. Nothing is installed.
    fn start_again(&self);
}

/// The world around the updater.
pub trait UpdaterOutside {
    /// Asks for JSON, with the headers of [`RELEASE_HISTORY_HEADERS`].
    fn fetch_json(&self, url: &str) -> LocalBoxFuture<'static, Result<JsonAnswer, Caught>>;

    /// `execFileAsync`
    fn run_program(
        &self,
        file: &'static str,
        arguments: Vec<String>,
        options: ExecOptions,
    ) -> LocalBoxFuture<'static, Result<ExecOutput, ExecError>>;

    /// Whether there is a file or a folder.
    fn exists(&self, path: &str) -> bool;

    /// Whether there is a file. It follows links.
    fn is_file(&self, path: &str) -> bool;

    fn folder_entries(&self, path: &str) -> Option<Vec<String>>;

    fn read_text(&self, path: &str) -> Option<String>;

    /// Whether the user may write into the folder.
    fn can_write(&self, folder: &str) -> LocalBoxFuture<'static, bool>;
}

pub const RELEASE_HISTORY_HEADERS: [(&str, &str); 2] = [
    ("Accept", "application/vnd.github+json"),
    ("User-Agent", "Kangentic"),
];

/// What does not change while the app runs.
#[derive(Debug, Clone)]
pub struct UpdaterSettings {
    pub is_packaged: bool,
    pub version: String,
    pub platform: Platform,
    /// `process.resourcesPath`
    pub resources_path: String,
    /// The program that runs.
    pub executable: String,
    /// Who signs the app on macOS (`apple-team-id.json`).
    pub apple_team: &'static str,
}

/// The app, as the updater asks it.
pub struct UpdaterDeps {
    pub is_auto_update_enabled: Box<dyn Fn() -> bool>,
    pub agents: Rc<dyn AgentActivitySource>,
}

/// What the updater works with.
pub struct UpdaterParts {
    pub settings: UpdaterSettings,
    pub engine: Rc<dyn UpdateEngine>,
    pub outside: Rc<dyn UpdaterOutside>,
    pub record: Rc<dyn InstallRecord>,
    /// The versions in the home folder. `None` where the package manager installs every update, and off Linux.
    pub home: Option<Rc<dyn HomeUpdates>>,
    pub timers: Rc<Timers>,
    pub tasks: Rc<dyn Tasks>,
    pub quit_cause: Arc<QuitCause>,
    pub usage: Arc<dyn UsageEvents>,
    pub reports: Arc<dyn ErrorReports>,
}

/// Why a check is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckReason {
    Schedule,
    Wake,
    Network,
    Manual,
}

impl CheckReason {
    /// The reason the page sends with `update:check`.
    #[must_use]
    pub fn from_page(reason: &Value) -> Self {
        if reason == "network" {
            Self::Network
        } else {
            Self::Manual
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Wake => "wake",
            Self::Network => "network",
            Self::Manual => "manual",
        }
    }
}

/// Whether `sudo` can work with no terminal to ask in, and else how the question failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SudoElevation {
    CannotElevate,
    CanElevate,
    Unknown(ExecFailureKind),
}

/// `probeSudoElevation(probe)`, from how `sudo -n true` ended.
#[must_use]
pub fn sudo_elevation_of(probe: &Result<ExecOutput, ExecError>) -> SudoElevation {
    let Err(error) = probe else {
        return SudoElevation::CanElevate;
    };
    let failure = exec_run_failure_of(error);
    if failure.kind == ExecFailureKind::ExitCode && failure.exit_code != Some(0) {
        SudoElevation::CannotElevate
    } else {
        SudoElevation::Unknown(failure.kind)
    }
}

/// `pacmanFilesListDirectory(filesList, directory)`
#[must_use]
pub fn pacman_files_list_directory(files_list: &str, directory: &str) -> bool {
    let relative = format!("{}/", directory.trim_matches('/'));
    files_list
        .split('\n')
        .any(|line| js::trim(line) == relative)
}

/// What the page's one line and its button say of a block.
#[derive(Default)]
struct Remedy {
    install_command: Option<String>,
    download_url: Option<String>,
}

/// A package that was downloaded, or was unpacked by an earlier run.
struct Arrived {
    version: String,
    file: Option<String>,
    release_notes: Option<RawReleaseNotes>,
    release_date: Option<String>,
}

/// Where the published versions come from.
struct GitHubReleases {
    outside: Rc<dyn UpdaterOutside>,
    reporter: ChokepointReporter,
}

const RELEASE_HISTORY_RATE_LIMITED: &str = "ReleaseHistoryRateLimited";

impl Releases for GitHubReleases {
    fn fetch_json(&self, url: &str) -> LocalBoxFuture<'static, Result<Value, Caught>> {
        let answer = self.outside.fetch_json(url);
        Box::pin(async move {
            match answer.await? {
                JsonAnswer::Json(json) => Ok(json),
                JsonAnswer::Status(status) => {
                    let name = match status {
                        403 | 429 => RELEASE_HISTORY_RATE_LIMITED,
                        _ => "ReleaseHistoryHttpError",
                    };
                    Err(Caught::named(
                        name,
                        &format!("Release history answered {status}"),
                    ))
                }
            }
        })
    }

    fn failed(&self, error: &Caught) {
        tracing::warn!("[UPDATER] Could not load the release history: {error}");
        if error.error().name.as_deref() != Some(RELEASE_HISTORY_RATE_LIMITED) {
            self.reporter.report(error, ChokepointDetails::default());
        }
    }
}

type Answer<T> = Shared<LocalBoxFuture<'static, T>>;

/// The updater. It lives on the main thread. The answers to the page's messages are [`status`](Self::status),
/// [`release_history`](Self::release_history), [`request_check`](Self::request_check),
/// [`request_restart`](Self::request_restart) and [`cancel_restart`](Self::cancel_restart).
pub struct Updater {
    this: Weak<Self>,
    parts: UpdaterParts,
    deps: Option<UpdaterDeps>,
    release_history: Rc<ReleaseHistory>,
    unpack_reporter: ChokepointReporter,
    window: RefCell<Option<Rc<dyn MessageTarget>>>,
    status: RefCell<UpdateStatus>,
    /// The setting, as it was last told.
    is_automatic: Cell<bool>,
    installs_on_quit: Cell<bool>,
    /// The update arrived while the end of the app could install it. One that came before has to be announced again.
    download_installs_on_quit: Cell<bool>,
    /// "Restart to update" began an install, so the quit that follows is not the user's own.
    is_install_started: Cell<bool>,
    first_check: Cell<Option<TimerId>>,
    checks: Cell<Option<TimerId>>,
    /// The first try failed, and an error of the second is not worth another report.
    is_check_retrying: Cell<bool>,
    is_download_retrying: Cell<bool>,
    /// It outlives a block, which only says that the install failed.
    is_downloaded: Cell<bool>,
    downloaded_file: RefCell<Option<String>>,
    check_in_flight: RefCell<Option<Answer<()>>>,
    last_check_ended_ms: Cell<f64>,
    restart_waiter: RefCell<Option<Rc<RestartWaiter>>>,
    /// The one block that a later check may end.
    is_blocked_for_disk_space: Cell<bool>,
    /// This run downloads the deb and unpacks it into the home folder.
    unpacks_at_home: Cell<bool>,
    /// Nothing else is downloaded meanwhile, because that empties the folder of the deb.
    is_unpacking: Cell<bool>,
    /// How often an unpack of each version was cut off.
    passing_unpack_failures: RefCell<HashMap<String, u32>>,
    /// The releases this Linux is too old for. Neither the home folder nor the package manager gets them.
    unsupported_versions: RefCell<HashSet<String>>,
    running_app_signing: RefCell<Option<Answer<RunningAppSigning>>>,
    sudo_probe: RefCell<Option<Answer<SudoElevation>>>,
    reported_errors: RefCell<HashSet<String>>,
}

/// Whether a check may be drawn over this phase.
const fn is_check_phase(phase: UpdatePhase) -> bool {
    matches!(
        phase,
        UpdatePhase::Idle | UpdatePhase::UpToDate | UpdatePhase::Checking
    )
}

fn after_failed(phase: UpdatePhase) -> UpdatePhase {
    if phase == UpdatePhase::Checking {
        UpdatePhase::Idle
    } else {
        phase
    }
}

impl Updater {
    #[must_use]
    pub fn new(parts: UpdaterParts, deps: Option<UpdaterDeps>) -> Rc<Self> {
        let releases = Rc::new(GitHubReleases {
            outside: parts.outside.clone(),
            reporter: ChokepointReporter::new("updater_history", parts.reports.clone()),
        });
        let status = UpdateStatus {
            phase: UpdatePhase::Idle,
            password_required: parts.settings.platform == Platform::Linux,
            supported: false,
            version: None,
            release_notes: None,
            release_date: None,
            last_checked_at: None,
            waiting_agent_count: None,
            blocked: None,
        };
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            release_history: ReleaseHistory::new(releases, parts.settings.version.clone()),
            unpack_reporter: ChokepointReporter::new("updater_home_unpack", parts.reports.clone()),
            parts,
            deps,
            window: RefCell::default(),
            status: RefCell::new(status),
            is_automatic: Cell::new(true),
            installs_on_quit: Cell::new(true),
            download_installs_on_quit: Cell::default(),
            is_install_started: Cell::default(),
            first_check: Cell::default(),
            checks: Cell::default(),
            is_check_retrying: Cell::default(),
            is_download_retrying: Cell::default(),
            is_downloaded: Cell::default(),
            downloaded_file: RefCell::default(),
            check_in_flight: RefCell::default(),
            last_check_ended_ms: Cell::default(),
            restart_waiter: RefCell::default(),
            is_blocked_for_disk_space: Cell::default(),
            unpacks_at_home: Cell::default(),
            is_unpacking: Cell::default(),
            passing_unpack_failures: RefCell::default(),
            unsupported_versions: RefCell::default(),
            running_app_signing: RefCell::default(),
            sudo_probe: RefCell::default(),
            reported_errors: RefCell::default(),
        })
    }

    /// `initUpdater(mainWindow, deps)`. In a build that cannot update itself nothing is started, and each message
    /// does nothing.
    pub fn init(&self, window: Rc<dyn MessageTarget>, setting: &AutoUpdateSetting) {
        let UpdaterSettings {
            is_packaged,
            platform,
            resources_path,
            executable,
            ..
        } = &self.parts.settings;
        if !is_packaged {
            return;
        }
        if self.is_owned_by_pacman() {
            tracing::info!("[UPDATER] Skipping init: pacman owns this install.");
            return;
        }
        self.window.replace(Some(window));
        let manifest = platform.join(&[resources_path, "app-update.yml"]);
        if !self.parts.outside.exists(&manifest) {
            tracing::warn!(
                "[UPDATER] Skipping init: app-update.yml not found in the resources directory."
            );
            self.track_error("missing_manifest".to_owned());
            return;
        }
        if let Some(home) = &self.parts.home {
            // An rpm system needs the rpm once it has a version that it cannot run from the home folder.
            let unpacks_at_home = !(home.is_rpm() && home.has_version_for_package_manager());
            self.unpacks_at_home.set(unpacks_at_home);
            self.parts.engine.download_for_home(unpacks_at_home);
        }
        self.set_status(|status| status.supported = true);
        let deps = self.deps.as_ref();
        self.follow_auto_update_setting(deps.is_none_or(|deps| (deps.is_auto_update_enabled)()));
        let this = self.this.clone();
        setting.set_listener(Some(Rc::new(move |enabled| {
            if let Some(this) = this.upgrade() {
                this.follow_auto_update_setting(enabled);
            }
        })));
        let needs_no_password = match platform {
            Platform::MacOs => {
                let applications = platform.dirname(&bundle_path_from_executable(executable));
                Some(self.parts.outside.can_write(&applications))
            }
            // Before a download. Each one that arrives says it for its version.
            Platform::Linux => {
                let unpacks_at_home = self.unpacks_at_home.get();
                Some(Box::pin(std::future::ready(unpacks_at_home)) as LocalBoxFuture<'static, bool>)
            }
            Platform::Windows => None,
        };
        if let Some(needs_no_password) = needs_no_password {
            self.spawn(async move |this| {
                let password_required = !needs_no_password.await;
                if password_required != this.status.borrow().password_required {
                    this.set_status(|status| status.password_required = password_required);
                }
            });
        }

        let first_check = self.after(INITIAL_DELAY, |this| {
            this.start_scheduled_check();
            let checks = this.every(CHECK_INTERVAL, Self::start_scheduled_check);
            this.checks.set(Some(checks));
        });
        self.first_check.set(Some(first_check));
    }

    fn after(&self, delay: Duration, work: impl FnOnce(&Self) + 'static) -> TimerId {
        let this = self.this.clone();
        self.parts.timers.after(delay, move || {
            if let Some(this) = this.upgrade() {
                work(&this);
            }
        })
    }

    fn every(&self, period: Duration, work: impl Fn(&Self) + 'static) -> TimerId {
        let this = self.this.clone();
        self.parts.timers.every(period, move || {
            if let Some(this) = this.upgrade() {
                work(&this);
            }
        })
    }

    fn spawn(&self, work: impl AsyncFnOnce(Rc<Self>) + 'static) {
        if let Some(this) = self.this.upgrade() {
            self.parts
                .tasks
                .spawn(Box::pin(async move { work(this).await }));
        }
    }

    /// `updateUpdaterWindow(mainWindow)`: the window was built anew.
    pub fn update_window(&self, window: Rc<dyn MessageTarget>) {
        self.window.replace(Some(window));
    }

    /// `stopUpdaterTimers()`
    pub fn stop_timers(&self) {
        for timer in [&self.first_check, &self.checks] {
            if let Some(timer) = timer.take() {
                self.parts.timers.clear(timer);
            }
        }
        self.cancel_waiter();
    }

    fn cancel_waiter(&self) {
        let waiter = self.restart_waiter.borrow().clone();
        if let Some(waiter) = waiter {
            waiter.cancel();
        }
    }

    /// `getUpdateStatus()`
    #[must_use]
    pub fn status(&self) -> UpdateStatus {
        self.status.borrow().clone()
    }

    fn phase(&self) -> UpdatePhase {
        self.status.borrow().phase
    }

    fn set_status(&self, change: impl FnOnce(&mut UpdateStatus)) {
        change(&mut self.status.borrow_mut());
        let window = self.window.borrow().clone();
        if let Some(window) = window.filter(|window| !window.is_destroyed()) {
            window.send(ipc::UPDATE_STATUS, &[json!(self.status())]);
        }
    }

    /// `update:releaseHistory`
    pub fn release_history(&self) -> LocalBoxFuture<'static, ReleaseHistoryResult> {
        self.release_history
            .get(self.status.borrow().version.as_deref())
    }

    /// `isOwnedByPacman()`: then pacman updates the app, and the app must not.
    fn is_owned_by_pacman(&self) -> bool {
        let UpdaterSettings {
            platform,
            resources_path,
            ..
        } = &self.parts.settings;
        if *platform != Platform::Linux {
            return false;
        }
        // A version in the home folder is on nobody's list.
        let home = self.parts.home.as_ref();
        let folder = home.map_or_else(|| resources_path.clone(), |home| home.package_folder());
        let outside = &self.parts.outside;
        let entries = outside
            .folder_entries(PACMAN_LOCAL_DATABASE)
            .unwrap_or_default();
        entries
            .iter()
            .filter(|entry| entry.starts_with("kangentic-"))
            .filter_map(|entry| {
                outside.read_text(&platform.join(&[PACMAN_LOCAL_DATABASE, entry, "files"]))
            })
            .any(|files| pacman_files_list_directory(&files, &folder))
    }

    fn set_installs_on_quit(&self, installs: bool) {
        self.installs_on_quit.set(installs);
        self.parts.engine.set_installs_on_quit(installs);
    }

    /// `quitMayInstall()`. On Linux an install asks for a password, so none starts at a quit.
    fn quit_may_install(&self) -> bool {
        self.is_automatic.get() && self.parts.settings.platform != Platform::Linux
    }

    /// `downloadNeedsArming()`: the update arrived while a quit could not install it, and now a quit may.
    fn download_needs_arming(&self) -> bool {
        self.quit_may_install() && self.is_downloaded.get() && !self.download_installs_on_quit.get()
    }

    /// `followAutoUpdateSetting(enabled)`. Turned off, it counts at once. Turned on after an update arrived, the engine
    /// has to announce that one again, because on macOS only then it is unpacked. A blocked one is left alone.
    pub fn follow_auto_update_setting(&self, enabled: bool) {
        self.is_automatic.set(enabled);
        if let Some(home) = &self.parts.home {
            home.note_auto_update(enabled);
        }
        if !self.status.borrow().supported {
            return;
        }
        if !self.download_needs_arming() {
            self.set_installs_on_quit(self.quit_may_install());
            return;
        }
        if self.phase() == UpdatePhase::Blocked {
            return;
        }
        tracing::info!("[UPDATER] Automatic updates turned on: arming the downloaded update.");
        let first_try = self.parts.engine.download_update();
        self.spawn(async move |this| {
            // An error of it was an event before. One that was just ending answers and announces nothing.
            if first_try.await.is_ok()
                && this.download_needs_arming()
                && this.phase() != UpdatePhase::Blocked
            {
                let second_try = this.parts.engine.download_update();
                // The engine told of its failure as an event before it answered.
                let _ = second_try.await;
            }
        });
    }

    /// `saveUpdateTrigger(word)`, before the app ends.
    fn save_trigger(&self, word: UpdateTriggerWord) {
        let Some(version) = self.status.borrow().version.clone() else {
            return;
        };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the clock gives whole milliseconds"
        )]
        let started_at = self.parts.timers.now_ms() as i64;
        self.parts.record.patch(&UpdateInstallRecord {
            trigger: Some(UpdateTrigger {
                word,
                version,
                started_at: started_at.into(),
                installer_pid: None,
            }),
            ..UpdateInstallRecord::default()
        });
    }

    /// `noteInstallOnQuit(exitCode)`: the app ends, and that installs the update. macOS does not look at the setting
    /// again, because it has unpacked the update by then.
    pub fn note_install_on_quit(&self, exit_code: i32) {
        let is_armed = self.is_downloaded.get()
            && self.download_installs_on_quit.get()
            && (self.parts.settings.platform == Platform::MacOs || self.installs_on_quit.get());
        if exit_code == 0 && !self.is_install_started.get() && is_armed {
            self.save_trigger(UpdateTriggerWord::Quit);
        }
    }

    fn start_scheduled_check(&self) {
        drop(self.request_check(CheckReason::Schedule));
    }

    /// `requestUpdateCheck(reason)`. The check goes on when nobody waits for the answer.
    pub fn request_check(&self, reason: CheckReason) -> LocalBoxFuture<'static, ()> {
        let nothing = || Box::pin(std::future::ready(()));
        if !self.status.borrow().supported {
            return nothing();
        }
        if let Some(check) = &*self.check_in_flight.borrow() {
            return Box::pin(check.clone());
        }
        let is_optional = matches!(reason, CheckReason::Wake | CheckReason::Network);
        if is_optional
            && self.parts.timers.now_ms() - self.last_check_ended_ms.get() < CHECK_DEDUPE_MS
        {
            return nothing();
        }
        tracing::info!("[UPDATER] Checking for updates ({})...", reason.as_str());
        let after_failed_check = after_failed(self.phase());
        let (ended, end) = oneshot::channel();
        let check: LocalBoxFuture<'static, ()> = Box::pin(async move {
            let _ = end.await;
        });
        let check = check.shared();
        self.check_in_flight.replace(Some(check.clone()));
        let first_try = self.parts.engine.check_for_updates();
        self.spawn(async move |this| {
            this.check_with_retry(first_try).await;
            this.check_in_flight.take();
            let now_ms = this.parts.timers.now_ms();
            this.last_check_ended_ms.set(now_ms);
            this.set_status(|status| {
                status.last_checked_at = Some(iso_text(now_ms));
                if status.phase == UpdatePhase::Checking {
                    status.phase = after_failed_check;
                }
            });
            let _ = ended.send(());
        });
        Box::pin(check)
    }

    /// `checkWithRetry()`, of which the first try has started.
    async fn check_with_retry(&self, first_try: LocalBoxFuture<'static, Result<(), String>>) {
        if first_try.await.is_ok() {
            return;
        }
        tracing::info!("[UPDATER] Check failed, retrying in 30s...");
        self.is_check_retrying.set(true);
        self.sleep(RETRY_DELAY).await;
        if let Err(error) = self.parts.engine.check_for_updates().await {
            tracing::error!("[UPDATER] Check failed after retry: {error}");
        }
        self.is_check_retrying.set(false);
    }

    /// `downloadWithRetry()`, of which the first try has started.
    async fn download_with_retry(&self, first_try: LocalBoxFuture<'static, Result<(), String>>) {
        let Err(error) = first_try.await else {
            return;
        };
        tracing::info!("[UPDATER] Download failed, retrying in 30s: {error}");
        self.is_download_retrying.set(true);
        self.sleep(RETRY_DELAY).await;
        if let Err(error) = self.parts.engine.download_update().await {
            tracing::error!("[UPDATER] Download failed after retry: {error}");
        }
        self.is_download_retrying.set(false);
    }

    async fn sleep(&self, delay: Duration) {
        let (wake, woken) = oneshot::channel();
        self.parts.timers.after(delay, move || {
            let _ = wake.send(());
        });
        let _ = woken.await;
    }

    /// The agents that a restart would cut off, with those that are being started.
    #[must_use]
    pub fn count_working(&self) -> usize {
        let deps = self.deps.as_ref();
        deps.map_or(0, |deps| deps.agents.count_working())
    }

    /// `requestRestart()`: at once, or when the last agent is done. The answer says to the toast whether to open the page,
    /// which shows the wait.
    pub fn request_restart(&self) -> UpdateInstallAnswer {
        if !self.is_downloaded.get() || self.phase() == UpdatePhase::Blocked {
            return UpdateInstallAnswer::Unavailable;
        }
        let deps = self.deps.as_ref();
        let Some(deps) = deps.filter(|_| self.count_working() > 0) else {
            self.install_and_quit();
            return UpdateInstallAnswer::Restarting;
        };
        let waiter = self
            .restart_waiter
            .borrow_mut()
            .get_or_insert_with(|| {
                let events = Rc::new(Waiting(self.this.clone()));
                let UpdaterParts { timers, tasks, .. } = &self.parts;
                RestartWaiter::new(timers.clone(), tasks.clone(), deps.agents.clone(), events)
            })
            .clone();
        waiter.start();
        UpdateInstallAnswer::Waiting
    }

    /// `cancelRestart()`
    pub fn cancel_restart(&self) {
        self.cancel_waiter();
        self.end_waiting();
    }

    fn end_waiting(&self) {
        if self.phase() == UpdatePhase::Waiting {
            self.set_status(|status| {
                status.phase = UpdatePhase::Ready;
                status.waiting_agent_count = None;
            });
        }
    }

    fn install_and_quit(&self) {
        self.end_waiting();
        self.parts.quit_cause.note(QuitBy::Update);
        self.is_install_started.set(true);
        self.save_trigger(UpdateTriggerWord::Restart);
        let version = self.status.borrow().version.clone();
        if let Some((home, version)) = self.parts.home.as_ref().zip(version)
            && home.is_installed(&version)
        {
            home.select(&version);
            self.parts.engine.start_again();
            return;
        }
        self.parts.engine.quit_and_install();
    }

    /// `quitAndInstallIfUpdatePending()`: for a restart the app wants for another reason.
    pub fn quit_and_install_if_pending(&self) -> bool {
        let installs = self.is_downloaded.get() && self.installs_on_quit.get();
        if installs {
            self.install_and_quit();
        }
        installs
    }

    /// `notifyUpdateBlocked(message, remedy)`
    fn block(&self, message: String, remedy: Remedy) {
        self.cancel_waiter();
        self.is_blocked_for_disk_space.set(false);
        self.set_status(|status| {
            status.phase = UpdatePhase::Blocked;
            status.waiting_agent_count = None;
            status.blocked = Some(UpdateBlockedInfo {
                message,
                install_command: remedy.install_command,
                download_url: remedy.download_url,
            });
        });
    }

    fn block_for_disk_space(&self) {
        self.block(
            t!("Free up disk space to install this update."),
            Remedy::default(),
        );
        self.is_blocked_for_disk_space.set(true);
    }

    /// What the engine told.
    pub fn on_event(&self, event: UpdateEvent) {
        match event {
            UpdateEvent::Checking => {
                if is_check_phase(self.phase()) {
                    self.set_status(|status| status.phase = UpdatePhase::Checking);
                }
            }
            UpdateEvent::NotAvailable => {
                if is_check_phase(self.phase()) {
                    self.set_status(|status| {
                        status.phase = UpdatePhase::UpToDate;
                        status.version = None;
                        status.release_notes = None;
                        status.release_date = None;
                    });
                }
            }
            UpdateEvent::Available {
                version,
                release_notes,
                release_date,
            } => self.available(version, release_notes, release_date),
            UpdateEvent::Downloaded {
                version,
                file,
                release_notes,
                release_date,
            } => self.downloaded(Arrived {
                version,
                file,
                release_notes,
                release_date,
            }),
            UpdateEvent::Unpacked => {
                if self.is_blocked_for_disk_space.get() && self.phase() == UpdatePhase::Blocked {
                    tracing::info!(
                        "[UPDATER] Squirrel unpacked the update the disk had no room for."
                    );
                    self.is_blocked_for_disk_space.set(false);
                    self.set_status(|status| {
                        status.phase = UpdatePhase::Ready;
                        status.blocked = None;
                    });
                }
            }
            UpdateEvent::Error(error) => self.failed(&error),
        }
    }

    /// Whether the version is unpacked, so that the next start may open it.
    fn is_installed_at_home(&self, version: &str) -> bool {
        let home = self.parts.home.as_ref();
        home.is_some_and(|home| home.is_installed(version))
    }

    /// Whether this run can do nothing with the version: this Linux is too old for it, or it takes the rpm, which the next start
    /// downloads.
    fn is_not_for_this_run(&self, version: &str) -> bool {
        self.unsupported_versions.borrow().contains(version)
            || self.needs_rpm_at_next_launch(version)
    }

    fn needs_rpm_at_next_launch(&self, version: &str) -> bool {
        let home = self.parts.home.as_ref();
        self.unpacks_at_home.get()
            && home.is_some_and(|home| home.is_rpm() && !home.can_install(version))
    }

    /// Takes back an update that this run cannot offer yet. One that is ready stays, and so does a restart that waits.
    fn drop_unfinished_update(&self) {
        let is_open = matches!(
            self.phase(),
            UpdatePhase::Checking | UpdatePhase::Downloading
        );
        if !is_open && !self.is_blocked_for_disk_space.get() {
            return;
        }
        self.is_blocked_for_disk_space.set(false);
        self.set_status(|status| {
            status.phase = UpdatePhase::Idle;
            status.version = None;
            status.release_date = None;
            status.blocked = None;
        });
    }

    /// Takes back an offered update whose package is gone, because a later download took its place and would be installed for it.
    /// One in the home folder needs no package, so it stays.
    fn withdraw_replaced_update(&self) {
        let version = self.status.borrow().version.clone();
        let is_at_home = version.is_some_and(|version| self.is_installed_at_home(&version));
        if !self.is_downloaded.get() || is_at_home {
            return;
        }
        self.cancel_waiter();
        self.is_downloaded.set(false);
        self.download_installs_on_quit.set(false);
        self.downloaded_file.take();
        self.is_blocked_for_disk_space.set(false);
        self.set_status(|status| {
            status.phase = UpdatePhase::Idle;
            status.version = None;
            status.release_notes = None;
            status.release_date = None;
            status.blocked = None;
            status.waiting_agent_count = None;
        });
    }

    fn available(
        &self,
        version: String,
        release_notes: Option<RawReleaseNotes>,
        release_date: Option<String>,
    ) {
        if self.is_unpacking.get() {
            return;
        }
        if self.is_not_for_this_run(&version) {
            self.drop_unfinished_update();
            return;
        }
        // An earlier run unpacked it, and nobody has opened it since.
        if !self.is_downloaded.get() && self.is_installed_at_home(&version) {
            self.announce(Arrived {
                version,
                file: None,
                release_notes,
                release_date,
            });
            return;
        }
        let is_known = self.status.borrow().version.as_ref() == Some(&version);
        if self.is_downloaded.get() && is_known {
            if self.is_blocked_for_disk_space.get() {
                tracing::info!("[UPDATER] Retrying an update the disk had no room for.");
                let download = self.parts.engine.download_update();
                // An error of it was an event before.
                self.parts.tasks.spawn(Box::pin(download.map(drop)));
            }
            return;
        }
        tracing::info!("[UPDATER] Update available, downloading...");
        let phase_before = self.phase();
        if is_check_phase(phase_before) {
            self.set_status(|status| {
                status.phase = UpdatePhase::Downloading;
                status.version = Some(version);
                status.release_date = release_date;
            });
        }
        let first_try = self.parts.engine.download_update();
        self.spawn(async move |this| {
            this.download_with_retry(first_try).await;
            let is_there = this.is_downloaded.get() || this.is_unpacking.get();
            if is_there || this.phase() != UpdatePhase::Downloading {
                return;
            }
            this.set_status(|status| {
                status.phase = after_failed(phase_before);
                status.version = None;
                status.release_date = None;
            });
        });
    }

    fn downloaded(&self, arrived: Arrived) {
        if self.is_not_for_this_run(&arrived.version) {
            self.drop_unfinished_update();
            return;
        }
        let home = self
            .parts
            .home
            .as_ref()
            .filter(|home| self.unpacks_at_home.get() && home.can_install(&arrived.version));
        let Some((home, deb)) = home.zip(arrived.file.clone()) else {
            self.announce(arrived);
            return;
        };
        if self.is_unpacking.replace(true) {
            return;
        }
        let (home, unpacking) = (Rc::clone(home), home.install(&arrived.version, &deb));
        self.spawn(async move |this| {
            let unpacked = unpacking.await;
            let is_offered = this.may_be_offered(&*home, &arrived.version, unpacked);
            this.is_unpacking.set(false);
            if !is_offered {
                return;
            }
            if this.needs_rpm_at_next_launch(&arrived.version) {
                this.drop_unfinished_update();
            } else {
                this.announce(arrived);
            }
        });
    }

    /// What an unpack left to do. The answer is whether the update is offered, from the home folder or for the package manager.
    fn may_be_offered(
        &self,
        home: &dyn HomeUpdates,
        version: &str,
        unpacked: Result<Unpacked, Caught>,
    ) -> bool {
        let error = match unpacked {
            Ok(unpacked) => {
                tracing::info!("[UPDATER] Unpack of the update for the home folder: {unpacked:?}");
                match unpacked {
                    Unpacked::Ready => return true,
                    Unpacked::NeedsPackage => {
                        home.leave_to_package_manager(version);
                        return true;
                    }
                    Unpacked::UnsupportedSystem => {
                        // Once a run, or every check would unpack it again.
                        let mut versions = self.unsupported_versions.borrow_mut();
                        versions.insert(version.to_owned());
                        drop(versions);
                        self.withdraw_replaced_update();
                        self.drop_unfinished_update();
                        return false;
                    }
                }
            }
            Err(error) => error,
        };
        // The end of the app cut it short. The next start does it all again.
        if self.parts.reports.is_shutting_down() {
            return false;
        }
        if is_no_space_error(&error) {
            tracing::info!("[UPDATER] No disk space to unpack the update.");
            // One full disk is one count, however many checks meet it.
            if !self.is_blocked_for_disk_space.get() {
                self.track_error("unpack_no_space".to_owned());
            }
            self.set_status(|status| status.version = Some(version.to_owned()));
            self.block_for_disk_space();
            return false;
        }
        let is_short =
            error_code_of(error.error()).is_some_and(|code| PASSING_UNPACK_CODES.contains(&code));
        let facts = error.facts();
        let was_cut_off = facts.killed == Some(true) || facts.signal.is_some();
        if was_cut_off || is_short {
            let mut failures = self.passing_unpack_failures.borrow_mut();
            let count = failures.entry(version.to_owned()).or_default();
            if *count + 1 < UNPACK_TRY_LIMIT {
                *count += 1;
                drop(failures);
                tracing::info!(
                    "[UPDATER] The unpack was cut short, trying again at the next check."
                );
                self.drop_unfinished_update();
                return false;
            }
        }
        // A warning: the package manager still installs it.
        let details = ChokepointDetails {
            tags: [("stage".to_owned(), "unpack".to_owned())].into(),
            level: ReportLevel::Warning,
            ..ChokepointDetails::default()
        };
        self.unpack_reporter.report(&error, details);
        home.leave_to_package_manager(version);
        true
    }

    fn announce(&self, arrived: Arrived) {
        let Arrived {
            version,
            file,
            release_notes,
            release_date,
        } = arrived;
        tracing::info!("[UPDATER] Update downloaded: {version}");
        self.is_downloaded.set(true);
        self.downloaded_file.replace(file);
        // The engine reads it right after this event.
        let installs_on_quit = self.quit_may_install();
        self.download_installs_on_quit.set(installs_on_quit);
        self.set_installs_on_quit(installs_on_quit);
        self.parts.record.patch(&UpdateInstallRecord {
            downloaded_version: Some(version.clone()),
            ..UpdateInstallRecord::default()
        });
        let is_known = self.status.borrow().version.as_ref() == Some(&version);
        if self.phase() == UpdatePhase::Blocked && is_known {
            // On macOS the system unpacks the download next, and that is what the disk had no room for.
            let unpacks_next =
                self.parts.settings.platform == Platform::MacOs && self.installs_on_quit.get();
            if !self.is_blocked_for_disk_space.get() || unpacks_next {
                return;
            }
        }
        self.is_blocked_for_disk_space.set(false);
        let is_linux = self.parts.settings.platform == Platform::Linux;
        let is_at_home = is_linux && self.is_installed_at_home(&version);
        self.set_status(|status| {
            // It says what a restart does, which asks the same.
            if is_linux {
                status.password_required = !is_at_home;
            }
            if status.phase != UpdatePhase::Waiting {
                status.phase = UpdatePhase::Ready;
            }
            status.version = Some(version);
            status.release_notes = Some(normalize_release_notes(release_notes));
            status.release_date = release_date;
            status.blocked = None;
        });
    }

    fn track_error(&self, message: String) {
        let props = [
            ("source".to_owned(), PropValue::from("updater")),
            ("message".to_owned(), PropValue::from(message)),
        ];
        self.parts
            .usage
            .track_event("app_error", Some(props.into_iter().collect()));
    }

    /// Counts and reports an error, or says why not. Most are of the network or of the computer.
    fn failed(&self, error: &Caught) {
        tracing::error!("[UPDATER] Error: {}", strip_url_queries(&error.to_string()));
        // The app stays open after an install that failed, so a quit later is the user's. Not once the app is ending,
        // because a check can still fail then.
        if !self.parts.reports.is_shutting_down() {
            self.is_install_started.set(false);
        }
        if self.is_check_retrying.get() || self.is_download_retrying.get() {
            return;
        }
        let text = strip_url_queries(&error.error().message);
        let preview: String = text.chars().take(80).collect();
        if is_transient_updater_error(error) {
            tracing::info!("[UPDATER] Suppressing transient error telemetry: {preview}");
            return;
        }
        if self.is_blocked_for_disk_space.get() && is_no_space_error(error) {
            tracing::info!("[UPDATER] Full disk again, already counted: {preview}");
            return;
        }
        self.track_error(sanitize_error_message(&text));
        let not_reported =
            |what: &str| tracing::info!("[UPDATER] Counting but not reporting {what}: {preview}");
        if has_transient_network_cause(error) {
            not_reported("a transient feed failure");
        } else if is_elevation_denied_error(error) {
            not_reported("a denied elevation prompt");
        } else if is_authorization_refused_error(error) {
            not_reported("a refused macOS authorization");
            if !is_authorization_canceled_error(error) {
                self.block(
                    t!("macOS needs an administrator to install this update."),
                    Remedy::default(),
                );
            }
        } else if is_read_only_volume_error(error) {
            not_reported("a read-only volume");
            self.block(
                t!("Move Kangentic to Applications to keep it updated."),
                Remedy::default(),
            );
        } else if is_no_space_error(error) {
            not_reported("a full disk");
            self.block_for_disk_space();
        } else if is_signature_requirement_error(error) {
            let error = error.clone();
            self.spawn(async move |this| this.signature_refused(&error).await);
        } else if is_package_manager_missing_error(error) {
            not_reported("a missing package manager");
            let remedy = self.release_page_remedy();
            self.block(error.error().message.clone(), remedy);
        } else if is_sudo_fallback_failure(error) {
            let error = error.clone();
            self.spawn(async move |this| this.sudo_fallback_failed(&error, &preview).await);
        } else if is_resource_unavailable_error(error) {
            not_reported("a transient EAGAIN");
        } else if is_prerelease_with_no_matching_release(error, &self.parts.settings.version) {
            not_reported("a prerelease with no matching release");
        } else {
            self.report_structural_failure(error, &[]);
        }
    }

    fn release_page_remedy(&self) -> Remedy {
        Remedy {
            download_url: Some(release_page_url(self.status.borrow().version.as_deref())),
            install_command: None,
        }
    }

    /// Reports an error once a run.
    fn report_structural_failure(&self, error: &Caught, extra_tags: &[(&str, &str)]) {
        let name = error_name_of(error.error());
        let code = error_code_of(error.error());
        let key = match code {
            Some(code) => format!("{name}:{code}"),
            None => format!("{name}:none:{}", first_frame_of(error)),
        };
        if !self.reported_errors.borrow_mut().insert(key) {
            return;
        }
        let tags = [("source", "updater")].iter().chain(extra_tags);
        let details = ReportDetails {
            tags: tags
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            fingerprint: code.map(|code| ["updater", name, code].map(str::to_owned).to_vec()),
            ..ReportDetails::default()
        };
        self.parts
            .reports
            .report_handled_error(&without_url_queries(error), details);
        error.mark_reported();
    }

    /// `handleSignatureRequirement(error)`. The same text comes when the release has the wrong signer, so it is
    /// reported whoever signed this copy.
    async fn signature_refused(&self, error: &Caught) {
        let signing = self
            .running_app_signing
            .borrow_mut()
            .get_or_insert_with(|| {
                let outside = self.parts.outside.clone();
                let UpdaterSettings {
                    platform,
                    executable,
                    apple_team,
                    ..
                } = self.parts.settings.clone();
                let signing: LocalBoxFuture<'static, RunningAppSigning> = Box::pin(async move {
                    let run =
                        |file, arguments, options| outside.run_program(file, arguments, options);
                    let bundle = bundle_path_from_executable(&executable);
                    read_running_app_signing(&bundle, apple_team, platform, run).await
                });
                signing.shared()
            })
            .clone();
        let signing = signing.await;
        if signing != RunningAppSigning::OurTeam {
            let remedy = Remedy {
                download_url: Some(format!("{RELEASES_PAGE_URL}/latest")),
                install_command: None,
            };
            self.block(t!("Download Kangentic again to keep it updated."), remedy);
        }
        let tags = [("source", "updater"), ("running_signing", signing.as_str())];
        let details = ReportDetails {
            tags: tags
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .into(),
            fingerprint: Some(
                SIGNATURE_REQUIREMENT_FINGERPRINT
                    .map(str::to_owned)
                    .to_vec(),
            ),
            ..ReportDetails::default()
        };
        self.parts
            .reports
            .report_handled_error(&signature_requirement_report(error), details);
    }

    /// `handleSudoFallbackFailure(error)`: asks `sudo` itself whether it was the password. One install fails twice in a
    /// row, and both wait for the same answer.
    async fn sudo_fallback_failed(&self, error: &Caught, preview: &str) {
        let probe = self
            .sudo_probe
            .borrow_mut()
            .get_or_insert_with(|| {
                let options = ExecOptions {
                    timeout: Some(SUDO_PROBE_TIMEOUT),
                    ..ExecOptions::default()
                };
                let arguments = vec!["-n".to_owned(), "true".to_owned()];
                let ran = self.parts.outside.run_program("sudo", arguments, options);
                let this = self.this.clone();
                let probe: LocalBoxFuture<'static, SudoElevation> = Box::pin(async move {
                    let elevation = sudo_elevation_of(&ran.await);
                    if let Some(this) = this.upgrade() {
                        this.sudo_probe.take();
                    }
                    elevation
                });
                probe.shared()
            })
            .clone();
        match probe.await {
            SudoElevation::CanElevate => {
                self.report_structural_failure(error, &[("sudo_probe", "can-elevate")]);
            }
            SudoElevation::Unknown(failure) => {
                let tags = [
                    ("sudo_probe", "unknown"),
                    ("sudo_probe_failure", failure.as_str()),
                ];
                self.report_structural_failure(error, &tags);
            }
            SudoElevation::CannotElevate => {
                tracing::info!(
                    "[UPDATER] Counting but not reporting a sudo fallback that cannot prompt: {preview}"
                );
                let has_command =
                    |name: &str| has_system_command(name, |path| self.parts.outside.is_file(path));
                let file = self.downloaded_file.borrow().clone();
                let install_command =
                    file.and_then(|file| linux_install_command(&file, has_command));
                let remedy = match install_command {
                    None => self.release_page_remedy(),
                    install_command => Remedy {
                        install_command,
                        download_url: None,
                    },
                };
                self.block(
                    t!("No graphical password prompt, such as pkexec, is installed."),
                    remedy,
                );
            }
        }
    }
}

/// What the [`RestartWaiter`] of an updater tells it.
struct Waiting(Weak<Updater>);

impl WaiterEvents for Waiting {
    fn working_count(&self, count: usize) {
        if let Some(updater) = self.0.upgrade() {
            updater.set_status(|status| {
                status.phase = UpdatePhase::Waiting;
                status.waiting_agent_count = Some(Number::from(count));
            });
        }
    }

    fn all_idle(&self) {
        if let Some(updater) = self.0.upgrade() {
            updater.install_and_quit();
        }
    }
}

/// `new Date(time).toISOString()`, for a time the clock gave.
fn iso_text(time_ms: f64) -> String {
    kangentic_activity_tracking::local_time::iso_text(time_ms).unwrap_or_default()
}

#[cfg(test)]
mod tests;

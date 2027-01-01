//! The Updates page and the update that waits: `updater-store.ts`.

use kangentic_shared_types::{
    ReleaseHistoryEntry, ReleaseHistoryResult, UpdateInstallAnswer, UpdatePhase, UpdateStatus,
};
use serde::{Deserialize, Serialize};

use crate::handle::{handle, state};
use crate::window::{Answer, Window};
use crate::{Running, Shared};

/// What updating needs besides [`Window`].
pub trait UpdaterWindow: Window {
    /// `updater.getStatus`
    fn update_status(&self) -> Answer<UpdateStatus>;
    /// `updater.getReleaseHistory`
    fn release_history(&self) -> Answer<ReleaseHistoryResult>;
    /// `updater.checkForUpdate`
    fn check_for_update(&self) -> Answer<()>;
    /// `updater.installUpdate`
    fn install_update(&self) -> Answer<UpdateInstallAnswer>;
    /// `updater.cancelInstall`
    fn cancel_install(&self) -> Answer<()>;
}

/// `INITIAL_UPDATE_STATUS`
#[must_use]
pub fn initial_update_status() -> UpdateStatus {
    UpdateStatus {
        phase: UpdatePhase::Idle,
        password_required: false,
        supported: false,
        version: None,
        release_notes: None,
        release_date: None,
        last_checked_at: None,
        waiting_agent_count: None,
        blocked: None,
    }
}

/// The list of releases on the page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum ReleaseHistory {
    /// Not asked for, so the page asks.
    #[default]
    Idle,
    Loading,
    Ok {
        releases: Shared<Vec<ReleaseHistoryEntry>>,
    },
    Error,
}

impl ReleaseHistory {
    /// Whether an update to `version` makes the list out of date. A version it was asked for already does not,
    /// so a list that lacks it is not loaded over and over.
    fn needs_reload(&self, version: Option<&str>, requested_for: Option<&str>) -> bool {
        let Some(version) = version.filter(|version| Some(*version) != requested_for) else {
            return false;
        };
        match self {
            Self::Error => true,
            Self::Ok { releases } => !releases.iter().any(|release| release.version == version),
            Self::Idle | Self::Loading => false,
        }
    }
}

/// What the start of the app found out about the version that ran before.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchCheckResult {
    /// Whether the app opens on the Updates page, because this version is new.
    pub landing: bool,
    pub previous_version: String,
    pub running_version: String,
}

state! {
    /// The update, and the page with the releases.
    UpdaterState,
    /// The parts of [`UpdaterState`].
    UpdaterField {
        status: Shared<UpdateStatus> = Status "status" or initial_update_status().into(),
        page_open: bool = PageOpen "pageOpen",
        history: ReleaseHistory = History "history",
        /// The version that waited when the list was asked for.
        history_requested_for: Option<String> = HistoryRequestedFor "historyRequestedFor",
        expanded_versions: Shared<Vec<String>> = ExpandedVersions "expandedVersions",
        checking: bool = Checking "checking",
        new_update_toast_id: Option<String> = NewUpdateToastId "newUpdateToastId",
        launch_checked: bool = LaunchChecked "launchChecked",
        landing: bool = Landing "landing",
        previous_version: Option<String> = PreviousVersion "previousVersion",
    }
}

impl UpdaterState {
    /// Ends the check at the start of the app, once. A new version opens the page in the same change.
    pub fn finish_launch_check(&mut self, result: LaunchCheckResult) {
        if self.launch_checked {
            return;
        }
        self.launch_checked = true;
        if result.landing {
            self.landing = true;
            self.page_open = true;
            self.previous_version = Some(result.previous_version);
            self.expanded_versions = vec![result.running_version].into();
        }
    }

    pub fn end_landing(&mut self) {
        self.landing = false;
    }

    pub fn receive_status(&mut self, status: UpdateStatus) {
        if self.history.needs_reload(
            status.version.as_deref(),
            self.history_requested_for.as_deref(),
        ) {
            self.history = ReleaseHistory::Idle;
        }
        self.status = status.into();
    }

    /// Opens the page, which asks again for a list that failed.
    pub fn open_page(&mut self) {
        self.page_open = true;
        if self.history == ReleaseHistory::Error {
            self.history = ReleaseHistory::Idle;
        }
    }

    pub fn close_page(&mut self) {
        self.page_open = false;
    }

    pub fn toggle_page(&mut self) {
        if self.page_open {
            self.close_page();
        } else {
            self.open_page();
        }
    }

    pub fn toggle_expanded(&mut self, version: &str) {
        self.expanded_versions.change(|versions| {
            if versions.iter().any(|expanded| expanded == version) {
                versions.retain(|expanded| expanded != version);
            } else {
                versions.push(version.to_owned());
            }
        });
    }

    pub fn set_new_update_toast_id(&mut self, toast_id: Option<String>) {
        self.new_update_toast_id = toast_id;
    }
}

handle! {
    /// The update of the app, and what can be done with it.
    Updater: UpdaterState, UpdaterField, UpdaterWindow, ()
}

impl Updater {
    pub fn load_status(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            match this.window().update_status().await {
                Ok(status) => {
                    this.set(|state| state.receive_status(status));
                }
                Err(error) => this
                    .window()
                    .report_failure("updater", "load_status", &error),
            }
        })
    }

    /// Asks for the releases, unless they are here or on their way.
    pub fn load_history(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let state = this.get();
            if matches!(
                state.history,
                ReleaseHistory::Loading | ReleaseHistory::Ok { .. }
            ) {
                return;
            }
            let requested_for = state.status.version.clone();
            this.set(|state| {
                state.history = ReleaseHistory::Loading;
                state.history_requested_for.clone_from(&requested_for);
            });
            let loaded = match this.window().release_history().await {
                Ok(ReleaseHistoryResult::Ok { releases, .. }) => ReleaseHistory::Ok {
                    releases: releases.into(),
                },
                Ok(ReleaseHistoryResult::Failed { .. }) => ReleaseHistory::Error,
                Err(error) => {
                    this.window()
                        .report_failure("updater", "load_history", &error);
                    ReleaseHistory::Error
                }
            };
            // Another version may have come while this was under way.
            let reload = loaded.needs_reload(
                this.get().status.version.as_deref(),
                requested_for.as_deref(),
            );
            this.set(|state| state.history = if reload { ReleaseHistory::Idle } else { loaded });
        })
    }

    pub fn check_now(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            if this.get().checking {
                return;
            }
            this.set(|state| state.checking = true);
            if let Err(error) = this.window().check_for_update().await {
                this.window().report_failure("updater", "check", &error);
            }
            this.set(|state| state.checking = false);
        })
    }

    /// What the core made of it. None when the question failed, which is reported then.
    pub fn restart_to_update(&self) -> Running<Option<UpdateInstallAnswer>> {
        let this = self.clone();
        self.start(async move {
            match this.window().install_update().await {
                Ok(answer) => Some(answer),
                Err(error) => {
                    this.window().report_failure("updater", "install", &error);
                    None
                }
            }
        })
    }

    pub fn cancel_restart(&self) {
        let this = self.clone();
        drop(self.start(async move {
            if let Err(error) = this.window().cancel_install().await {
                this.window()
                    .report_failure("updater", "cancel_install", &error);
            }
        }));
    }
}

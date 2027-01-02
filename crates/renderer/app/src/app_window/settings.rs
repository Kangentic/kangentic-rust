//! What the stores of the settings, the projects and the accounts ask of the app.
//!
//! Each function has the name of its call to the main process in the store's own trait.

use super::AppWindow;
use crate::app::account_toasts::{describe_account_switch_result, describe_plan_still_refused};
use indexmap::IndexMap;
use kangentic_shared_types::{
    AgentAccountLoginRequest, AgentAccountLoginStart, AgentAccountPlanCheckResult,
    AgentAccountSwitchResult, AgentAccountsList, AgentDetectionInfo, AnnouncementArchiveEntry,
    AppConfig, BoardsByProject, ConfigPatch, ConfigSetResult, CreatedProjectBoard, DesignGuideEdit,
    GitDetectResult, LeftoverStopOutcome, MobileBridgeStatus, MobileCapabilityVerb,
    MobilePairedDevice, MobileStartPairingResult, OrUnknown, PausedTasksByProject, Project,
    ProjectBoardCreateInput, ProjectBoardDeleteResult, ProjectCreateInput, ProjectDeleteResult,
    ProjectEnsureGitResult, ProjectGroup, ProjectGroupCreateInput, ProjectOpenByPathOverrides,
    ProjectPathProbe, ProjectRelocateOptions, ProjectRelocateResult, ReleaseHistoryResult,
    RenamedProjectBoard, ReorderedProjectBoards, SshClearHostDataResult, SshClientStatus,
    SshConfigHost, SshDetectClientOptions, SshDirectoryListing, SshHostAddInput, SshHostKeyProbe,
    SshHostProgram, SshHostStatus, SshHostUpdateInput, SshRemoteFolderProbe, ThemeMode,
    UpdateInstallAnswer, UpdateStatus, UpdaterCheckForUpdateReason,
};
use kangentic_ui_stores::accounts::AccountsWindow;
use kangentic_ui_stores::announcements::AnnouncementsWindow;
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::leftover_processes::LeftoverProcessesWindow;
use kangentic_ui_stores::mobile::MobileWindow;
use kangentic_ui_stores::pop_out::PopOutWindow;
use kangentic_ui_stores::pr_sign_in::PrSignInWindow;
use kangentic_ui_stores::projects::ProjectWindow;
use kangentic_ui_stores::ssh::SshWindow;
use kangentic_ui_stores::updater::UpdaterWindow;
use kangentic_ui_stores_board::window::{Answer, Toast, ToastVariant};
use kangentic_window_api::messages::{
    accounts, agents, analytics, announcements, app, config, git, leftover_processes,
    local_artifacts, mobile, pop_out, project_boards, project_groups, projects, ssh, updater,
};

impl AccountsWindow for AppWindow {
    fn accounts(&self) -> Answer<AgentAccountsList> {
        self.ask(accounts::List {})
    }

    fn refresh_account_usage(&self) -> Answer<()> {
        self.ask(accounts::RefreshUsage {})
    }

    fn start_account_login(
        &self,
        request: &AgentAccountLoginRequest,
    ) -> Answer<AgentAccountLoginStart> {
        self.ask(accounts::StartLogin {
            request: request.clone(),
        })
    }

    fn cancel_account_login(&self, login_id: &str) -> Answer<()> {
        self.ask(accounts::CancelLogin {
            login_id: login_id.to_owned(),
        })
    }

    fn reorder_accounts(&self, agent: &str, ordered_ids: &[String]) -> Answer<()> {
        self.ask(accounts::Reorder {
            agent: agent.to_owned(),
            ordered_ids: ordered_ids.to_vec(),
        })
    }

    fn switch_account(&self, account_id: &str) -> Answer<AgentAccountSwitchResult> {
        self.ask(accounts::SwitchTo {
            account_id: account_id.to_owned(),
        })
    }

    fn remove_account(&self, account_id: &str) -> Answer<()> {
        self.ask_only(accounts::Remove {
            account_id: account_id.to_owned(),
        })
    }

    fn check_account_plan(&self, account_id: &str) -> Answer<AgentAccountPlanCheckResult> {
        self.ask(accounts::CheckPlan {
            account_id: account_id.to_owned(),
        })
    }

    fn account_switch_toast(&self, result: &AgentAccountSwitchResult) -> Toast {
        let (variant, text) = describe_account_switch_result(result);
        Toast::new(variant, text.title, text.message)
    }

    fn plan_still_refused_toast(&self, result: &AgentAccountPlanCheckResult) -> Toast {
        let text = describe_plan_still_refused(result);
        Toast::new(ToastVariant::Warning, text.title, text.message)
    }
}

impl AnnouncementsWindow for AppWindow {
    fn announcement_history(&self) -> Answer<Vec<AnnouncementArchiveEntry>> {
        self.ask(announcements::GetHistory {})
    }

    fn mark_announcement_read(&self, announcement_id: &str) -> Answer<()> {
        self.ask(announcements::MarkRead {
            announcement_id: announcement_id.to_owned(),
        })
    }
}

impl ConfigWindow for AppWindow {
    fn config(&self) -> Answer<AppConfig> {
        self.ask(config::Get { project_id: None })
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.ask(config::GetGlobal {})
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.ask(config::Set {
            config: patch.clone(),
        })
    }

    fn set_config_now(&self, patch: &ConfigPatch) {
        self.tell(config::SetSync {
            config: patch.clone(),
        });
    }

    fn project_overrides(&self, project_path: &str) -> Answer<Option<ConfigPatch>> {
        self.ask(config::GetProjectOverridesByPath {
            project_path: project_path.to_owned(),
        })
    }

    fn set_project_overrides(
        &self,
        project_path: &str,
        overrides: &ConfigPatch,
    ) -> Answer<ConfigSetResult> {
        self.ask(config::SetProjectOverridesByPath {
            project_path: project_path.to_owned(),
            overrides: overrides.clone(),
        })
    }

    fn save_design_guide(&self, edit: &DesignGuideEdit) -> Answer<ConfigSetResult> {
        self.ask(local_artifacts::SaveDesignGuide { edit: edit.clone() })
    }

    fn app_version(&self) -> Answer<String> {
        self.ask(app::GetVersion {})
    }

    fn detect_git(&self, force_refresh: Option<bool>) -> Answer<GitDetectResult> {
        self.ask(git::Detect { force_refresh })
    }

    fn agents(&self, force_refresh: Option<bool>) -> Answer<Vec<AgentDetectionInfo>> {
        self.ask(agents::List {
            force_refresh,
            project_path: None,
        })
    }

    fn leave_settings_field(&self) {
        self.parts.page.leave_settings_field();
    }

    fn remember_theme(&self, theme: &OrUnknown<ThemeMode>) {
        self.parts.page.remember_theme(theme.as_str());
    }

    fn paint_theme(&self, theme: &OrUnknown<ThemeMode>) {
        self.parts.page.paint_theme(theme.as_str());
    }

    fn turn_motion(&self, on: bool) {
        self.parts.page.turn_motion(on);
    }
}

impl FeatureWindow for AppWindow {
    fn track_feature_used(&self, feature: &'static str) {
        self.tell(analytics::TrackFeatureUsed {
            feature: feature.to_owned(),
        });
    }
}

impl IdWindow for AppWindow {
    fn new_id(&self) -> String {
        self.parts.page.new_id()
    }
}

impl LeftoverProcessesWindow for AppWindow {
    fn stop_leftover_process(&self, process_id: &str) -> Answer<LeftoverStopOutcome> {
        self.ask(leftover_processes::Stop {
            process_id: process_id.to_owned(),
        })
    }

    fn check_leftover_processes(&self, process_ids: &[String]) -> Answer<Vec<String>> {
        self.ask(leftover_processes::Check {
            process_ids: process_ids.to_vec(),
        })
    }
}

impl MobileWindow for AppWindow {
    fn mobile_status(&self) -> Answer<MobileBridgeStatus> {
        self.ask(mobile::GetStatus {})
    }

    fn mobile_devices(&self) -> Answer<Vec<MobilePairedDevice>> {
        self.ask(mobile::ListDevices {})
    }

    fn start_mobile_pairing(&self) -> Answer<MobileStartPairingResult> {
        self.ask(mobile::StartPairing {})
    }

    fn cancel_mobile_pairing(&self) -> Answer<()> {
        self.ask(mobile::CancelPairing {})
    }

    fn revoke_mobile_device(&self, device_id: &str) -> Answer<()> {
        self.ask(mobile::RevokeDevice {
            device_id: device_id.to_owned(),
        })
    }

    fn rename_mobile_device(&self, device_id: &str, display_name: &str) -> Answer<()> {
        self.ask(mobile::RenameDevice {
            device_id: device_id.to_owned(),
            display_name: display_name.to_owned(),
        })
    }

    fn set_mobile_device_capabilities(
        &self,
        device_id: &str,
        capabilities: &[MobileCapabilityVerb],
    ) -> Answer<()> {
        self.ask(mobile::SetDeviceCapabilities {
            device_id: device_id.to_owned(),
            capabilities: capabilities.to_vec(),
        })
    }
}

impl PopOutWindow for AppWindow {
    fn open_pop_outs(&self) -> Answer<Vec<String>> {
        self.ask(pop_out::ListOpen {})
    }
}

impl PrSignInWindow for AppWindow {
    fn missing_pr_sign_ins(&self, pr_urls: &[String]) -> Answer<IndexMap<String, Option<String>>> {
        self.ask_as(git::PrSignInsMissing {
            pr_urls: pr_urls.to_vec(),
        })
    }
}

impl ProjectWindow for AppWindow {
    fn list_projects(&self) -> Answer<Vec<Project>> {
        self.ask(projects::List {})
    }

    fn create_project(&self, input: &ProjectCreateInput) -> Answer<Project> {
        self.ask(projects::Create {
            input: input.clone(),
        })
    }

    fn delete_project(&self, id: &str) -> Answer<ProjectDeleteResult> {
        self.ask(projects::Delete { id: id.to_owned() })
    }

    fn open_project(&self, id: &str) -> Answer<()> {
        self.ask(projects::Open { id: id.to_owned() })
    }

    fn open_project_row(&self) -> Answer<Option<Project>> {
        self.ask(projects::GetCurrent {})
    }

    fn open_project_by_path(
        &self,
        path: &str,
        overrides: Option<&ProjectOpenByPathOverrides>,
    ) -> Answer<Project> {
        self.ask(projects::OpenByPath {
            path: path.to_owned(),
            overrides: overrides.cloned(),
        })
    }

    fn probe_project_path(&self, path: &str) -> Answer<ProjectPathProbe> {
        self.ask(projects::ProbePath {
            path: path.to_owned(),
        })
    }

    fn ensure_git(&self, path: &str) -> Answer<ProjectEnsureGitResult> {
        self.ask(projects::EnsureGit {
            path: path.to_owned(),
        })
    }

    fn reorder_projects(&self, ids: &[String]) -> Answer<()> {
        self.ask(projects::Reorder { ids: ids.to_vec() })
    }

    fn rename_project(&self, id: &str, name: &str) -> Answer<Project> {
        self.ask(projects::Rename {
            id: id.to_owned(),
            name: name.to_owned(),
        })
    }

    fn relocate_project(
        &self,
        id: &str,
        path: &str,
        options: Option<ProjectRelocateOptions>,
    ) -> Answer<ProjectRelocateResult> {
        self.ask(projects::Relocate {
            id: id.to_owned(),
            new_path: path.to_owned(),
            options,
        })
    }

    fn set_project_group(&self, id: &str, group_id: Option<&str>) -> Answer<()> {
        self.ask(projects::SetGroup {
            project_id: id.to_owned(),
            group_id: group_id.map(str::to_owned),
        })
    }

    fn set_project_agent(&self, id: &str, agent: &str) -> Answer<Option<Project>> {
        self.ask_as(projects::SetDefaultAgent {
            id: id.to_owned(),
            agent_name: agent.to_owned(),
        })
    }

    fn set_project_model(&self, id: &str, model: Option<&str>) -> Answer<Option<Project>> {
        self.ask_as(projects::SetDefaultModel {
            id: id.to_owned(),
            model: model.map(str::to_owned),
        })
    }

    fn set_project_effort(&self, id: &str, effort: Option<&str>) -> Answer<Option<Project>> {
        self.ask_as(projects::SetDefaultEffort {
            id: id.to_owned(),
            effort: effort.map(str::to_owned),
        })
    }

    fn paused_tasks(&self) -> Answer<PausedTasksByProject> {
        self.ask(projects::PausedTasks {})
    }

    fn list_boards(&self) -> Answer<BoardsByProject> {
        self.ask(project_boards::List {})
    }

    fn create_board(
        &self,
        project_id: &str,
        input: &ProjectBoardCreateInput,
    ) -> Answer<CreatedProjectBoard> {
        self.ask(project_boards::Create {
            project_id: project_id.to_owned(),
            input: input.clone(),
        })
    }

    fn rename_board(
        &self,
        project_id: &str,
        board_id: &str,
        name: &str,
    ) -> Answer<RenamedProjectBoard> {
        self.ask(project_boards::Rename {
            project_id: project_id.to_owned(),
            board_id: board_id.to_owned(),
            name: name.to_owned(),
        })
    }

    fn reorder_boards(&self, project_id: &str, ids: &[String]) -> Answer<ReorderedProjectBoards> {
        self.ask(project_boards::Reorder {
            project_id: project_id.to_owned(),
            board_ids: ids.to_vec(),
        })
    }

    fn delete_board(&self, project_id: &str, board_id: &str) -> Answer<ProjectBoardDeleteResult> {
        self.ask(project_boards::Delete {
            project_id: project_id.to_owned(),
            board_id: board_id.to_owned(),
        })
    }

    fn list_groups(&self) -> Answer<Vec<ProjectGroup>> {
        self.ask(project_groups::List {})
    }

    fn create_group(&self, input: &ProjectGroupCreateInput) -> Answer<ProjectGroup> {
        self.ask(project_groups::Create {
            input: input.clone(),
        })
    }

    fn update_group(&self, id: &str, name: &str) -> Answer<ProjectGroup> {
        self.ask(project_groups::Update {
            id: id.to_owned(),
            name: name.to_owned(),
        })
    }

    fn delete_group(&self, id: &str) -> Answer<()> {
        self.ask(project_groups::Delete { id: id.to_owned() })
    }

    fn reorder_groups(&self, ids: &[String]) -> Answer<()> {
        self.ask(project_groups::Reorder { ids: ids.to_vec() })
    }

    fn set_group_collapsed(&self, id: &str, collapsed: bool) -> Answer<()> {
        self.ask(project_groups::SetCollapsed {
            id: id.to_owned(),
            collapsed,
        })
    }
}

impl SshWindow for AppWindow {
    fn detect_ssh_client(
        &self,
        options: Option<SshDetectClientOptions>,
    ) -> Answer<SshClientStatus> {
        self.ask(ssh::DetectClient { options })
    }

    fn list_ssh_hosts(&self) -> Answer<Vec<SshHostStatus>> {
        self.ask(ssh::ListHosts {})
    }

    fn probe_host_key(&self, destination: &str) -> Answer<SshHostKeyProbe> {
        self.ask(ssh::ProbeHostKey {
            destination: destination.to_owned(),
        })
    }

    fn list_ssh_config_hosts(&self) -> Answer<Vec<SshConfigHost>> {
        self.ask(ssh::ListConfigHosts {})
    }

    fn add_ssh_host(&self, input: &SshHostAddInput) -> Answer<SshHostStatus> {
        self.ask(ssh::AddHost {
            input: input.clone(),
        })
    }

    fn remove_ssh_host(&self, host_id: &str) -> Answer<()> {
        self.ask(ssh::RemoveHost {
            host_id: host_id.to_owned(),
        })
    }

    fn clear_ssh_host_data(&self, host_id: &str) -> Answer<SshClearHostDataResult> {
        self.ask(ssh::ClearHostData {
            host_id: host_id.to_owned(),
        })
    }

    fn update_ssh_host(&self, host_id: &str, input: &SshHostUpdateInput) -> Answer<SshHostStatus> {
        self.ask(ssh::UpdateHost {
            host_id: host_id.to_owned(),
            input: input.clone(),
        })
    }

    fn reconnect_ssh_host(&self, host_id: &str) -> Answer<SshHostStatus> {
        self.ask(ssh::ReconnectHost {
            host_id: host_id.to_owned(),
        })
    }

    fn ssh_host_program(&self, host_id: &str) -> Answer<SshHostProgram> {
        self.ask(ssh::HostProgram {
            host_id: host_id.to_owned(),
        })
    }

    fn check_key_file(&self, path: &str) -> Answer<()> {
        self.ask(ssh::CheckKeyFile {
            key_file_path: path.to_owned(),
        })
    }

    fn probe_changed_key(&self, host_id: &str) -> Answer<SshHostKeyProbe> {
        self.ask(ssh::ProbeChangedKey {
            host_id: host_id.to_owned(),
        })
    }

    fn trust_new_key(&self, host_id: &str, shown_fingerprint: &str) -> Answer<SshHostStatus> {
        self.ask(ssh::TrustNewKey {
            host_id: host_id.to_owned(),
            shown_fingerprint: shown_fingerprint.to_owned(),
        })
    }

    fn probe_remote_folder(&self, host_id: &str, path: &str) -> Answer<SshRemoteFolderProbe> {
        self.ask(ssh::ProbeRemoteFolder {
            host_id: host_id.to_owned(),
            folder_path: path.to_owned(),
        })
    }

    fn list_remote_directories(&self, host_id: &str, path: &str) -> Answer<SshDirectoryListing> {
        self.ask(ssh::ListDirectories {
            host_id: host_id.to_owned(),
            directory_path: path.to_owned(),
        })
    }
}

impl UpdaterWindow for AppWindow {
    fn update_status(&self) -> Answer<UpdateStatus> {
        self.ask(updater::GetStatus {})
    }

    fn release_history(&self) -> Answer<ReleaseHistoryResult> {
        self.ask(updater::GetReleaseHistory {})
    }

    fn check_for_update(&self) -> Answer<()> {
        self.ask(updater::CheckForUpdate {
            reason: UpdaterCheckForUpdateReason::Manual,
        })
    }

    fn install_update(&self) -> Answer<UpdateInstallAnswer> {
        self.ask(updater::InstallUpdate {})
    }

    fn cancel_install(&self) -> Answer<()> {
        self.ask(updater::CancelInstall {})
    }
}

//! The computers projects can be on, and the dialog that adds a project: `ssh-store.ts`.

use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    ProjectFolderLeft, SshClearHostDataResult, SshClientStatus, SshConfigHost,
    SshDetectClientOptions, SshDirectoryListing, SshHostAddInput, SshHostKeyProbe, SshHostProgram,
    SshHostStatus, SshHostUpdateInput, SshRemoteFolderProbe,
};
use serde::Serialize;

use crate::handle::{Latest, handle, state};
use crate::projects::Projects;
use crate::window::{Answer, Window};
use crate::{Running, Shared};

/// What the hosts need besides [`Window`].
pub trait SshWindow: Window {
    /// `ssh.detectClient`
    fn detect_ssh_client(&self, options: Option<SshDetectClientOptions>)
    -> Answer<SshClientStatus>;
    /// `ssh.listHosts`
    fn list_ssh_hosts(&self) -> Answer<Vec<SshHostStatus>>;
    /// `ssh.probeHostKey`
    fn probe_host_key(&self, destination: &str) -> Answer<SshHostKeyProbe>;
    /// `ssh.listConfigHosts`
    fn list_ssh_config_hosts(&self) -> Answer<Vec<SshConfigHost>>;
    /// `ssh.addHost`
    fn add_ssh_host(&self, input: &SshHostAddInput) -> Answer<SshHostStatus>;
    /// `ssh.removeHost`
    fn remove_ssh_host(&self, host_id: &str) -> Answer<()>;
    /// `ssh.clearHostData`
    fn clear_ssh_host_data(&self, host_id: &str) -> Answer<SshClearHostDataResult>;
    /// `ssh.updateHost`
    fn update_ssh_host(&self, host_id: &str, input: &SshHostUpdateInput) -> Answer<SshHostStatus>;
    /// `ssh.reconnectHost`
    fn reconnect_ssh_host(&self, host_id: &str) -> Answer<SshHostStatus>;
    /// `ssh.hostProgram`
    fn ssh_host_program(&self, host_id: &str) -> Answer<SshHostProgram>;
    /// `ssh.checkKeyFile`
    fn check_key_file(&self, path: &str) -> Answer<()>;
    /// `ssh.probeChangedKey`
    fn probe_changed_key(&self, host_id: &str) -> Answer<SshHostKeyProbe>;
    /// `ssh.trustNewKey`
    fn trust_new_key(&self, host_id: &str, shown_fingerprint: &str) -> Answer<SshHostStatus>;
    /// `ssh.probeRemoteFolder`
    fn probe_remote_folder(&self, host_id: &str, path: &str) -> Answer<SshRemoteFolderProbe>;
    /// `ssh.listDirectories`
    fn list_remote_directories(&self, host_id: &str, path: &str) -> Answer<SshDirectoryListing>;
}

/// What the dialog that adds a project shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AddProjectDialog {
    #[default]
    Closed,
    /// The choice between this computer and a host.
    Chooser {
        /// The group whose menu asked, which the project joins.
        #[serde(skip_serializing_if = "Option::is_none")]
        group_id: Option<String>,
    },
    Remote {
        host_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        group_id: Option<String>,
    },
}

state! {
    /// The hosts, and the `ssh` program that reaches them.
    SshState,
    /// The parts of [`SshState`].
    SshField {
        add_project_dialog: AddProjectDialog = AddProjectDialog "addProjectDialog",
        hosts: Shared<Vec<SshHostStatus>> = Hosts "hosts",
        hosts_loaded: bool = HostsLoaded "hostsLoaded",
        hosts_error: Option<String> = HostsError "hostsError",
        client: Option<Shared<SshClientStatus>> = Client "client",
    }
}

impl SshState {
    pub fn open_add_project_chooser(&mut self, group_id: Option<String>) {
        self.add_project_dialog = AddProjectDialog::Chooser { group_id };
    }

    pub fn open_add_remote_project(&mut self, host_id: &str, group_id: Option<String>) {
        self.add_project_dialog = AddProjectDialog::Remote {
            host_id: host_id.to_owned(),
            group_id,
        };
    }

    pub fn close_add_project_dialog(&mut self) {
        self.add_project_dialog = AddProjectDialog::Closed;
    }
}

handle! {
    /// The hosts, and what can be done with them.
    SshHosts: SshState, SshField, SshWindow, Latest, Projects
}

impl SshHosts {
    /// Reads the hosts. Only the answer to the newest call counts.
    pub fn load_hosts(&self) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let call = this.0.memory.next();
            let hosts = this.window().list_ssh_hosts().await;
            if !this.0.memory.is(call) {
                return;
            }
            this.set(|state| match hosts {
                Ok(hosts) => {
                    state.hosts = hosts.into();
                    state.hosts_loaded = true;
                    state.hosts_error = None;
                }
                Err(error) => state.hosts_error = Some(this.window().describe_error(&error)),
            });
        })
    }

    pub fn load_client(&self, options: Option<SshDetectClientOptions>) -> Running<()> {
        let this = self.clone();
        self.start(async move {
            let found = this.window().detect_ssh_client(options).await;
            let client = found.unwrap_or_else(|error| SshClientStatus {
                found: false,
                version: None,
                error: Some(this.window().describe_error(&error)),
            });
            this.set(|state| state.client = Some(client.into()));
        })
    }

    /// Reads the hosts and the projects again, both at once.
    async fn reload(&self) {
        futures_util::future::join(self.load_hosts(), self.others().load_projects()).await;
    }

    pub fn add_host(&self, input: &SshHostAddInput) -> Running<Result<SshHostStatus, CaughtError>> {
        let (this, added) = (self.clone(), self.window().add_ssh_host(input));
        self.start(async move {
            let status = added.await?;
            this.reload().await;
            Ok(status)
        })
    }

    /// Removes a host. Its projects leave the list, so another one opens when one of them was open.
    pub fn remove_host(&self, host_id: &str) -> Running<Result<(), CaughtError>> {
        let (this, removed) = (self.clone(), self.window().remove_ssh_host(host_id));
        self.start(async move {
            removed.await?;
            this.reload().await;
            this.others().settle_open_project().await;
            Ok(())
        })
    }

    /// Deletes what the app keeps for a host's projects, and tells which folders are still there.
    pub fn clear_host_data(
        &self,
        host_id: &str,
    ) -> Running<Result<Vec<ProjectFolderLeft>, CaughtError>> {
        let (this, cleared) = (self.clone(), self.window().clear_ssh_host_data(host_id));
        self.start(async move {
            let cleared = cleared.await?;
            this.reload().await;
            this.others().settle_open_project().await;
            Ok(cleared.folders_left)
        })
    }

    pub fn update_host(
        &self,
        host_id: &str,
        input: &SshHostUpdateInput,
    ) -> Running<Result<SshHostStatus, CaughtError>> {
        self.then_load_hosts(self.window().update_ssh_host(host_id, input))
    }

    pub fn reconnect_host(&self, host_id: &str) -> Running<Result<SshHostStatus, CaughtError>> {
        self.then_load_hosts(self.window().reconnect_ssh_host(host_id))
    }

    /// Trusts the key a host has now. `shown_fingerprint` is the one the person saw.
    pub fn trust_new_key(
        &self,
        host_id: &str,
        shown_fingerprint: &str,
    ) -> Running<Result<SshHostStatus, CaughtError>> {
        self.then_load_hosts(self.window().trust_new_key(host_id, shown_fingerprint))
    }

    fn then_load_hosts(
        &self,
        change: Answer<SshHostStatus>,
    ) -> Running<Result<SshHostStatus, CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let status = change.await?;
            this.load_hosts().await;
            Ok(status)
        })
    }

    #[must_use]
    pub fn probe_host_key(&self, destination: &str) -> Answer<SshHostKeyProbe> {
        self.window().probe_host_key(destination)
    }

    #[must_use]
    pub fn list_config_hosts(&self) -> Answer<Vec<SshConfigHost>> {
        self.window().list_ssh_config_hosts()
    }

    #[must_use]
    pub fn check_key_file(&self, path: &str) -> Answer<()> {
        self.window().check_key_file(path)
    }

    #[must_use]
    pub fn probe_changed_key(&self, host_id: &str) -> Answer<SshHostKeyProbe> {
        self.window().probe_changed_key(host_id)
    }

    #[must_use]
    pub fn host_program(&self, host_id: &str) -> Answer<SshHostProgram> {
        self.window().ssh_host_program(host_id)
    }

    #[must_use]
    pub fn probe_remote_folder(&self, host_id: &str, path: &str) -> Answer<SshRemoteFolderProbe> {
        self.window().probe_remote_folder(host_id, path)
    }

    #[must_use]
    pub fn list_directories(&self, host_id: &str, path: &str) -> Answer<SshDirectoryListing> {
        self.window().list_remote_directories(host_id, path)
    }
}

//! The hosts a user added, as the hosting asks for them: `SshHostRepository` over the global database.

use kangentic_database::{Stamps, SystemStamps};
use kangentic_db_repositories::{RepositoryError, SshHostRepository};
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::ssh_host_admin::HostRows;
use kangentic_shared_types::{SshHost, SshHostCreateInput};

use crate::core::outside::Log;
use crate::core::shared::AppProjects;

pub struct HostTable(pub AppProjects);

/// A database that does not answer is an error, and never a host that is not there.
#[expect(clippy::needless_pass_by_value, reason = "the shape `map_err` takes")]
pub fn unreadable(error: RepositoryError) -> HostError {
    HostError::new(error.to_string())
}

impl HostTable {
    fn rows<T>(
        &self,
        work: impl FnOnce(&SshHostRepository<'_>) -> std::result::Result<T, RepositoryError>,
    ) -> Result<T> {
        let database = self.0.databases.global();
        let database = database.map_err(|error| unreadable(error.into()))?;
        let stamps: &dyn Stamps = &SystemStamps;
        let rows = SshHostRepository::new(&*database, stamps, &self.0.dev_ports, &Log);
        work(&rows).map_err(unreadable)
    }
}

impl HostRows for HostTable {
    fn list(&self) -> Result<Vec<SshHost>> {
        self.rows(|rows| rows.list())
    }

    fn list_removed(&self) -> Result<Vec<SshHost>> {
        self.rows(|rows| rows.list_removed())
    }

    fn get_by_id(&self, host_id: &str) -> Result<Option<SshHost>> {
        self.rows(|rows| rows.get_by_id(host_id))
    }

    fn create(&self, name: &str, destination: &str) -> Result<SshHost> {
        self.rows(|rows| {
            rows.create(&SshHostCreateInput {
                name: name.to_owned(),
                destination: destination.to_owned(),
                key_path: None,
                key_created: None,
            })
        })
    }

    fn mark_removed(&self, host_id: &str) -> Result<()> {
        self.rows(|rows| rows.mark_removed(host_id).map(drop))
    }

    fn restore(&self, host_id: &str, name: &str) -> Result<Option<SshHost>> {
        self.rows(|rows| rows.restore(host_id, name))
    }

    fn set_key(&self, host_id: &str, key_path: Option<&str>, key_created: bool) -> Result<()> {
        self.rows(|rows| rows.set_key(host_id, key_path, key_created).map(drop))
    }

    fn rename(&self, host_id: &str, name: &str) -> Result<()> {
        self.rows(|rows| rows.rename(host_id, name).map(drop))
    }

    fn set_destination(&self, host_id: &str, destination: &str) -> Result<()> {
        self.rows(|rows| rows.set_destination(host_id, destination).map(drop))
    }

    fn delete(&self, host_id: &str) -> Result<()> {
        self.rows(|rows| rows.delete(host_id).map(drop))
    }
}

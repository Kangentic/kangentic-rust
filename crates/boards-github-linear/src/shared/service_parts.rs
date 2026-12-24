//! What a service with a sign-in of its own works with.

use std::path::PathBuf;
use std::sync::Arc;

use super::encrypted_secret_file::{EncryptedSecretFile, SecretFileNames};
use super::secrets::SecretVault;
use crate::outside::{Clock, Http, SecretFiles};

/// The outside, as such a service needs it.
#[derive(Clone)]
pub struct ServiceParts {
    /// The network.
    pub http: Arc<dyn Http>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// Encrypts what is saved.
    pub vault: Arc<SecretVault>,
    /// The files saved sign-ins are in.
    pub files: Arc<dyn SecretFiles>,
    /// `PATHS.configDir`: the folder of those files.
    pub config_folder: PathBuf,
}

impl ServiceParts {
    /// The file a sign-in is saved in. Make one per file and clone it, because its clones share a lock.
    #[must_use]
    pub fn secret_file(
        &self,
        file_name: &str,
        write_source: &'static str,
        log_prefix: &'static str,
        noun: &'static str,
    ) -> EncryptedSecretFile {
        let names = SecretFileNames {
            path: self.config_folder.join(file_name),
            write_source,
            log_prefix,
            noun,
        };
        EncryptedSecretFile::new(names, self.vault.clone(), self.files.clone())
    }
}

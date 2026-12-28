//! Asana's one saved sign-in, which a Disconnect deletes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::SecretFiles;
use kangentic_boards_shared::shared::encrypted_secret_file::EncryptedSecretFile;
use kangentic_boards_shared::shared::in_order::InOrder;
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use serde_json::json;

const FILE_NAME: &str = "asana-credentials.json";
const WRITE_SOURCE: &str = "asana_credential";
const LOG_PREFIX: &str = "[asana/credential-store]";

/// The file. Its clones share the order of their changes.
#[derive(Clone)]
pub(crate) struct SignInFile {
    file: EncryptedSecretFile,
    vault: Arc<SecretVault>,
    files: Arc<dyn SecretFiles>,
    path: PathBuf,
    /// Every change of the file goes through here, so that a deleted sign-in is not written back.
    changes: Arc<InOrder>,
}

impl SignInFile {
    pub(crate) fn new(parts: &ServiceParts) -> Self {
        Self {
            file: parts.secret_file(FILE_NAME, WRITE_SOURCE, LOG_PREFIX, "credential"),
            vault: parts.vault.clone(),
            files: parts.files.clone(),
            path: parts.config_folder.join(FILE_NAME),
            changes: Arc::default(),
        }
    }

    /// What the file holds, encrypted again when it was not in the current form.
    pub(crate) async fn load<T: Send + Sync + 'static>(
        &self,
        parse: impl FnOnce(&str) -> Result<Option<T>, BoardError> + Send,
    ) -> Option<T> {
        let read = self.file.read(parse).await?;
        if !read.should_rewrite {
            return Some(read.value);
        }
        let file = self.file.clone();
        let rewrite = self.changes.run(async move {
            // It leaves a file alone that has changed since.
            file.rewrite(&read).await;
            Ok(read.value)
        });
        rewrite.await.ok()
    }

    /// Encrypts the text and then saves it. As in the original, only the second part has a place in the order:
    /// a Disconnect while the text is encrypted deletes the old sign-in, and this one stays.
    pub(crate) async fn save(&self, plaintext: &str) -> Result<(), BoardError> {
        let stored = json!({ "encrypted": self.vault.encrypt(plaintext).await? });
        self.change(move |files, path| {
            // A write that fails is reported by the file system, and is no error here.
            files.write_json(path, &stored, WRITE_SOURCE);
            Ok(())
        })
        .await
    }

    /// Deletes the file, if there is one.
    pub(crate) async fn clear(&self) -> Result<(), BoardError> {
        self.change(|files, path| {
            if files.exists(path) {
                files.remove(path)?;
            }
            Ok(())
        })
        .await
    }

    async fn change(
        &self,
        change: impl FnOnce(&dyn SecretFiles, &Path) -> std::io::Result<()> + Send + 'static,
    ) -> Result<(), BoardError> {
        let (files, path) = (self.files.clone(), self.path.clone());
        let change = self.changes.run(async move {
            tokio::task::spawn_blocking(move || change(&*files, &path))
                .await
                .map_err(std::io::Error::from)
                .flatten()
                .map_err(|error| BoardError::Other(error.to_string()))
        });
        change.await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeHttp, FakeSecretStore, ServiceRig};

    const PATH: &str = "/config/asana-credentials.json";

    fn rig(re_encrypts: bool) -> (ServiceRig, SignInFile) {
        let store = FakeSecretStore {
            re_encrypts,
            ..FakeSecretStore::default()
        };
        let outside =
            ServiceRig::with_store("2026-11-17T12:00:00.000Z", FakeHttp::default(), store);
        let file = SignInFile::new(&outside.parts());
        (outside, file)
    }

    async fn stored(file: &SignInFile) -> Option<String> {
        file.load(|text| Ok(Some(text.to_owned()))).await
    }

    #[tokio::test]
    async fn a_disconnect_keeps_a_token_that_is_being_saved() {
        let (_, file) = rig(false);
        file.save("old").await.unwrap();
        let (saved, cleared) = tokio::join!(file.save("new"), file.clear());
        assert_eq!((saved, cleared), (Ok(()), Ok(())));
        assert_eq!(stored(&file).await.as_deref(), Some("new"));
    }

    #[tokio::test]
    async fn a_token_that_is_encrypted_again_does_not_come_back() {
        let (outside, file) = rig(true);
        file.save("old").await.unwrap();
        let read = file
            .file
            .read(|text| Ok(Some(text.to_owned())))
            .await
            .unwrap();
        // The rewrite is in the order before the Disconnect, and then after it.
        let rewrite = || {
            let (secret, read) = (file.file.clone(), read.clone());
            file.changes.run(async move {
                secret.rewrite(&read).await;
                Ok(())
            })
        };
        let first = rewrite();
        let (first, cleared) = tokio::join!(first, file.clear());
        assert_eq!((first, cleared), (Ok(()), Ok(())));
        assert_eq!(outside.files.text(PATH), None);

        file.save("old").await.unwrap();
        let (cleared, last) = tokio::join!(file.clear(), async { rewrite().await });
        assert_eq!((cleared, last), (Ok(()), Ok(())));
        assert_eq!(outside.files.text(PATH), None);

        // A new one that comes while the Disconnect waits for the rewrite stays.
        file.save("old").await.unwrap();
        let first = rewrite();
        let (first, cleared, saved) = tokio::join!(first, file.clear(), file.save("new"));
        assert_eq!((first, cleared, saved), (Ok(()), Ok(()), Ok(())));
        assert_eq!(stored(&file).await.as_deref(), Some("new"));
    }
}

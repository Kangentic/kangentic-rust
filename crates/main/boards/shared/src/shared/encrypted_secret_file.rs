//! A file that holds one encrypted text, `{ "encrypted": "..." }`.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::in_order::{blocking, lock};
use super::secrets::SecretVault;
use crate::answer::parse_json;
use crate::error::BoardError;
use crate::outside::SecretFiles;

/// Which file, and what a log calls it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretFileNames {
    /// Where it is.
    pub path: PathBuf,
    /// The name a failed write is reported under.
    pub write_source: &'static str,
    /// What a log line starts with.
    pub log_prefix: &'static str,
    /// What is in it.
    pub noun: &'static str,
}

/// The file. Its clones are the same file, and share the lock that keeps a rewrite from undoing a save.
#[derive(Clone)]
pub struct EncryptedSecretFile {
    names: SecretFileNames,
    vault: Arc<SecretVault>,
    files: Arc<dyn SecretFiles>,
    writing: Arc<Mutex<()>>,
}

/// What was read from it.
#[derive(Clone, PartialEq, Eq)]
pub struct ReadSecret<T> {
    /// The secret, as the reader understood it.
    pub value: T,
    /// The secret.
    pub plaintext: String,
    /// What the file holds.
    pub ciphertext: String,
    /// Whether it could be encrypted better now.
    pub should_rewrite: bool,
}

/// Without the secret.
impl<T> fmt::Debug for ReadSecret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReadSecret")
            .field("should_rewrite", &self.should_rewrite)
            .finish_non_exhaustive()
    }
}

impl EncryptedSecretFile {
    /// The file with these names.
    #[must_use]
    pub fn new(
        names: SecretFileNames,
        vault: Arc<SecretVault>,
        files: Arc<dyn SecretFiles>,
    ) -> Self {
        Self {
            names,
            vault,
            files,
            writing: Arc::default(),
        }
    }

    /// `readEncryptedSecretFile`: what the file holds. `None` when it is not there, when `parse` does not
    /// want it, and when it cannot be read, which only a log line tells.
    pub async fn read<T: Send>(
        &self,
        parse: impl FnOnce(&str) -> Result<Option<T>, BoardError> + Send,
    ) -> Option<ReadSecret<T>> {
        match self.try_read(parse).await {
            Ok(read) => read,
            Err(error) => {
                let SecretFileNames {
                    log_prefix, noun, ..
                } = self.names;
                tracing::warn!(error = error.name(), "{log_prefix} failed to load {noun}");
                None
            }
        }
    }

    async fn try_read<T>(
        &self,
        parse: impl FnOnce(&str) -> Result<Option<T>, BoardError> + Send,
    ) -> Result<Option<ReadSecret<T>>, BoardError> {
        let file = self.clone();
        let Some(ciphertext) = blocking(move || file.stored_ciphertext()).await?? else {
            return Ok(None);
        };
        let decrypted = self.vault.decrypt(&ciphertext).await?;
        Ok(parse(&decrypted.plaintext)?.map(|value| ReadSecret {
            value,
            plaintext: decrypted.plaintext,
            ciphertext,
            should_rewrite: decrypted.should_rewrite,
        }))
    }

    /// `writeEncryptedSecretFile`. A write that fails is reported by the file system, and is no error here.
    ///
    /// # Errors
    ///
    /// When the text cannot be encrypted.
    pub async fn write(&self, plaintext: &str) -> Result<(), BoardError> {
        self.write_and(plaintext, || {}).await
    }

    /// [`write`](Self::write), and then `after`, before anything else can change the file. It does not run
    /// when the text cannot be encrypted, because then the file is still the old one.
    pub async fn write_and(
        &self,
        plaintext: &str,
        after: impl FnOnce() + Send + 'static,
    ) -> Result<(), BoardError> {
        let encrypted = self.vault.encrypt(plaintext).await?;
        let file = self.clone();
        blocking(move || {
            let _writing = lock(&file.writing);
            file.store(&encrypted);
            after();
        })
        .await
    }

    /// `rewriteEncryptedSecretFile`: encrypts again what was read, unless the file has changed since. A
    /// failure is only logged, because the file still holds the secret.
    pub async fn rewrite<T>(&self, read: &ReadSecret<T>) {
        let result = async {
            let encrypted = self.vault.encrypt(&read.plaintext).await?;
            let (file, before) = (self.clone(), read.ciphertext.clone());
            blocking(move || {
                let _writing = lock(&file.writing);
                if matches!(file.stored_ciphertext(), Ok(Some(now)) if now == before) {
                    file.store(&encrypted);
                }
            })
            .await
        };
        if let Err(error) = result.await {
            let SecretFileNames {
                log_prefix, noun, ..
            } = self.names;
            tracing::warn!(
                error = error.name(),
                "{log_prefix} could not rewrite the {noun} in the current format"
            );
        }
    }

    /// Whether the file is there.
    pub async fn exists(&self) -> Result<bool, BoardError> {
        let file = self.clone();
        blocking(move || file.files.exists(&file.names.path)).await
    }

    /// Copies the file beside itself, with `suffix` after its name.
    pub async fn copy_aside(&self, suffix: String) -> Result<(), BoardError> {
        let file = self.clone();
        blocking(move || {
            let mut aside = file.names.path.clone().into_os_string();
            aside.push(suffix);
            file.files.copy(&file.names.path, &PathBuf::from(aside))
        })
        .await?
        .map_err(|error| BoardError::Other(error.to_string()))
    }

    /// Deletes the file.
    pub async fn remove(&self) -> Result<(), BoardError> {
        self.remove_if(|| true, || {}).await
    }

    /// Deletes the file if it `may_go`, and then runs `after`, also when it could not be deleted. Nothing
    /// else can change the file from the question to the end.
    pub async fn remove_if(
        &self,
        may_go: impl FnOnce() -> bool + Send + 'static,
        after: impl FnOnce() + Send + 'static,
    ) -> Result<(), BoardError> {
        let file = self.clone();
        blocking(move || {
            let _writing = lock(&file.writing);
            if !may_go() {
                return Ok(());
            }
            let removed = file.files.remove(&file.names.path);
            after();
            removed
        })
        .await?
        .map_err(|error| BoardError::Other(error.to_string()))
    }

    fn stored_ciphertext(&self) -> Result<Option<String>, BoardError> {
        if !self.files.exists(&self.names.path) {
            return Ok(None);
        }
        let text = self
            .files
            .read(&self.names.path)
            .map_err(|error| BoardError::Other(error.to_string()))?;
        Ok(parse_json(&text)?
            .get("encrypted")
            .and_then(Value::as_str)
            .filter(|ciphertext| !ciphertext.is_empty())
            .map(str::to_owned))
    }

    fn store(&self, encrypted: &str) {
        let stored = json!({ "encrypted": encrypted });
        self.files
            .write_json(&self.names.path, &stored, self.names.write_source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeSecretFiles, FakeSecretStore};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    const PATH: &str = "/config/widget-secret.json";

    struct Rig {
        store: Arc<FakeSecretStore>,
        files: Arc<FakeSecretFiles>,
        file: EncryptedSecretFile,
    }

    fn rig(content: Option<&str>) -> Rig {
        let store = Arc::new(FakeSecretStore::with_tag("v11"));
        let files = Arc::new(FakeSecretFiles::default());
        if let Some(content) = content {
            files.put(PATH, content);
        }
        let names = SecretFileNames {
            path: PATH.into(),
            write_source: "widget_secret",
            log_prefix: "[test/widget-secret]",
            noun: "widget",
        };
        let file = EncryptedSecretFile::new(
            names,
            Arc::new(SecretVault::new(store.clone())),
            files.clone(),
        );
        Rig { store, files, file }
    }

    fn envelope(plaintext: &str) -> String {
        json!({ "encrypted": ciphertext(plaintext) }).to_string()
    }

    fn ciphertext(plaintext: &str) -> String {
        format!("e{}", STANDARD.encode(format!("v11:{plaintext}")))
    }

    fn parsed(plaintext: &str) -> Result<Option<String>, BoardError> {
        Ok(Some(format!("parsed:{plaintext}")))
    }

    /// These are the cases of `encrypted-secret-file.test.ts`.
    #[tokio::test]
    async fn reads_the_secret_and_says_whether_to_rewrite_it() {
        for should_rewrite in [true, false] {
            let Rig { store, files, file } = rig(Some(&envelope("plain-secret")));
            store.set(|state| state.should_re_encrypt = should_rewrite);
            let read = file.read(parsed).await.unwrap();
            assert_eq!(
                (read.value.as_str(), read.plaintext.as_str()),
                ("parsed:plain-secret", "plain-secret")
            );
            assert_eq!(
                (read.ciphertext, read.should_rewrite),
                (ciphertext("plain-secret"), should_rewrite)
            );
            assert!(files.writes().is_empty());
        }
    }

    #[tokio::test]
    async fn is_empty_when_there_is_nothing_it_can_read() {
        for content in [
            None,
            Some(r#"{"someOtherKey":"value"}"#),
            Some(r#"{"encrypted":""}"#),
            Some("not-valid-json"),
            Some("null"),
            Some(r#"{"encrypted":"eZ2FyYmFnZQ=="}"#),
        ] {
            assert_eq!(rig(content).file.read(parsed).await, None, "{content:?}");
        }
        let Rig { file, .. } = rig(Some(&envelope("plain-secret")));
        assert_eq!(file.read(|_| Ok(None::<()>)).await, None);
        assert_eq!(
            file.read(|_| Err::<Option<()>, _>(BoardError::refusal("no")))
                .await,
            None
        );
    }

    #[tokio::test]
    async fn writes_the_encrypted_text_and_lives_with_a_failed_write() {
        let Rig { files, file, .. } = rig(None);
        file.write("plain-secret").await.unwrap();
        assert_eq!(files.writes(), ["widget_secret"]);
        assert_eq!(
            serde_json::from_str::<Value>(&files.text(PATH).unwrap()).unwrap(),
            json!({ "encrypted": ciphertext("plain-secret") })
        );
        files.refuse_writes();
        assert_eq!(file.write("another").await, Ok(()));
    }

    #[tokio::test]
    async fn rewrites_only_a_file_that_is_still_the_one_it_read() {
        let old = r#"{"encrypted":"pcGxhaW4tc2VjcmV0"}"#;
        for (now, rewritten) in [
            (Some(old), true),
            (None, false),
            (Some(r#"{"encrypted":"pbmV3"}"#), false),
            (Some("{}"), false),
            (Some("not-valid-json"), false),
        ] {
            let Rig { files, file, .. } = rig(Some(old));
            let read = file.read(parsed).await.unwrap();
            assert!(read.should_rewrite);
            match now {
                Some(now) => files.put(PATH, now),
                None => files.delete(PATH),
            }
            file.rewrite(&read).await;
            assert_eq!(!files.writes().is_empty(), rewritten, "{now:?}");
        }
    }

    #[tokio::test]
    async fn a_rewrite_that_cannot_encrypt_leaves_the_file() {
        let Rig { store, files, file } = rig(Some(&envelope("plain-secret")));
        let read = file.read(parsed).await.unwrap();
        // On Linux the vault first encrypts a probe, and that one would fail instead.
        file.vault.is_genuine_encryption_available().await.unwrap();
        store.set(|state| state.fail_next_encrypt = true);
        let log = kangentic_port_fixtures::Log::listen();
        file.rewrite(&read).await;
        assert!(files.writes().is_empty());
        let named = ["WARN", "[test/widget-secret] could not rewrite the widget"];
        log.assert_says(&named, &["plain-secret"]);
    }
}

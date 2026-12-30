//! The sign-ins of a service that runs on many servers, one per server, in one encrypted file.

use std::marker::PhantomData;
use std::sync::Arc;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Value, json};

use super::encrypted_secret_file::EncryptedSecretFile;
use super::in_order::InOrder;
use crate::answer::parse_json;
use crate::error::BoardError;
use crate::outside::Clock;

/// A sign-in to one server.
pub trait SiteCredential: Serialize + Clone + Send + Sync + 'static {
    /// The server's address.
    fn site(&self) -> &str;

    /// Reads one from the file, or `None` when it is not a whole one.
    fn from_stored(stored: &Value) -> Option<Self>;
}

/// The saved sign-ins, by server.
pub type Sites<Credential> = IndexMap<String, Credential>;

/// The file they are in. Its clones share the order of their saves.
#[derive(Clone)]
pub struct SiteCredentialStore<Credential> {
    file: EncryptedSecretFile,
    clock: Arc<dyn Clock>,
    saves: Arc<InOrder>,
    holds: PhantomData<fn() -> Credential>,
}

impl<Credential: SiteCredential> SiteCredentialStore<Credential> {
    /// `createSiteCredentialStore`
    #[must_use]
    pub fn new(file: EncryptedSecretFile, clock: Arc<dyn Clock>) -> Self {
        Self {
            file,
            clock,
            saves: Arc::default(),
            holds: PhantomData,
        }
    }

    /// Every sign-in that is whole. None when the file cannot be read.
    pub async fn load(&self) -> Sites<Credential> {
        let Some(read) = self.file.read(parse_stored).await else {
            return Sites::new();
        };
        if read.should_rewrite {
            self.file.rewrite(&read).await;
        }
        read.value
    }

    /// Saves one sign-in beside the others. Saves run one after the other, and to their end.
    ///
    /// The future fails when the text cannot be encrypted, or a file that cannot be read cannot be kept.
    pub fn save(
        &self,
        credential: Credential,
    ) -> impl Future<Output = Result<(), BoardError>> + Send + 'static {
        let store = self.clone();
        self.saves.run(async move {
            let mut sites = store.load_for_save().await?;
            sites.insert(credential.site().to_owned(), credential);
            store
                .file
                .write(&json!({ "sites": sites }).to_string())
                .await
        })
    }

    async fn load_for_save(&self) -> Result<Sites<Credential>, BoardError> {
        if let Some(read) = self.file.read(parse_stored).await {
            return Ok(read.value);
        }
        // The save replaces a file nobody can read here, so that one is kept.
        if self.file.exists().await? {
            let suffix = format!(".unreadable-{}", self.clock.now_ms());
            self.file.copy_aside(suffix).await?;
        }
        Ok(Sites::new())
    }
}

fn parse_stored<Credential: SiteCredential>(
    plaintext: &str,
) -> Result<Option<Sites<Credential>>, BoardError> {
    let mut stored = parse_json(plaintext)?;
    let sites: Vec<(String, Value)> = match stored.get_mut("sites").map(Value::take) {
        Some(Value::Object(sites)) => sites.into_iter().collect(),
        // `Object.entries` names the members of a list by their place.
        Some(Value::Array(sites)) => (0..)
            .map(|place: usize| place.to_string())
            .zip(sites)
            .collect(),
        _ => return Ok(None),
    };
    let whole = sites
        .into_iter()
        .filter_map(|(site, stored)| Some((site, Credential::from_stored(&stored)?)));
    Ok(Some(whole.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::encrypted_secret_file::SecretFileNames;
    use crate::shared::secrets::SecretVault;
    use crate::testing::{FakeSecretFiles, FakeSecretStore, FixedClock};
    use serde::Deserialize;

    const PATH: &str = "/config/credentials.json";

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Token {
        site: String,
        secret: String,
    }

    impl SiteCredential for Token {
        fn site(&self) -> &str {
            &self.site
        }

        fn from_stored(stored: &Value) -> Option<Self> {
            Self::deserialize(stored)
                .ok()
                .filter(|token| !token.secret.is_empty())
        }
    }

    fn token(site: &str, secret: &str) -> Token {
        Token {
            site: site.to_owned(),
            secret: secret.to_owned(),
        }
    }

    fn rig() -> (
        Arc<FakeSecretFiles>,
        EncryptedSecretFile,
        SiteCredentialStore<Token>,
    ) {
        let files = Arc::new(FakeSecretFiles::default());
        let names = SecretFileNames {
            path: PATH.into(),
            write_source: "credentials",
            log_prefix: "[test]",
            noun: "credentials",
        };
        let vault = Arc::new(SecretVault::new(Arc::new(FakeSecretStore::with_tag("v11"))));
        let file = EncryptedSecretFile::new(names, vault, files.clone());
        let store = SiteCredentialStore::new(file.clone(), Arc::new(FixedClock(1234)));
        (files, file, store)
    }

    /// From `bitbucket-credential-store.test.ts`.
    #[tokio::test]
    async fn keeps_one_sign_in_per_server_and_never_in_plain_text() {
        let (files, _, store) = rig();
        assert!(store.load().await.is_empty());
        let saves = [
            store.save(token("https://a.example", "first-secret")),
            store.save(token("https://b.example", "second")),
            store.save(token("https://a.example", "replacement")),
        ];
        // The last one is awaited first. They still run in order.
        for save in saves.into_iter().rev() {
            save.await.unwrap();
        }
        let sites: Vec<Token> = store.load().await.into_values().collect();
        assert_eq!(
            sites,
            [
                token("https://a.example", "replacement"),
                token("https://b.example", "second")
            ]
        );
        assert!(!files.text(PATH).unwrap().contains("replacement"));
    }

    #[tokio::test]
    async fn drops_a_sign_in_that_is_not_whole() {
        let (_, file, store) = rig();
        let stored = json!({ "sites": { "a": token("a", "good"), "b": token("b", ""), "c": 5 } });
        file.write(&stored.to_string()).await.unwrap();
        assert_eq!(
            store.load().await,
            Sites::from([("a".to_owned(), token("a", "good"))])
        );
        // The original takes a list too, and knows its members by their place.
        let stored = json!({ "sites": [5, token("a", "good")] });
        file.write(&stored.to_string()).await.unwrap();
        assert_eq!(
            store.load().await,
            Sites::from([("1".to_owned(), token("a", "good"))])
        );
    }

    #[tokio::test]
    async fn keeps_a_copy_of_a_file_it_cannot_read_before_it_replaces_it() {
        let (files, _, store) = rig();
        files.put(PATH, "not json");
        store.save(token("a", "new")).await.unwrap();
        assert_eq!(
            files.text(&format!("{PATH}.unreadable-1234")).as_deref(),
            Some("not json")
        );
        assert_eq!(store.load().await.len(), 1);
        files.put(PATH, "not json");
        files.refuse_writes();
        assert!(
            store.save(token("a", "newer")).await.is_err(),
            "nothing is replaced without a copy"
        );
        assert_eq!(files.text(PATH).as_deref(), Some("not json"));
    }

    #[tokio::test]
    async fn writes_a_sign_in_again_when_the_secret_store_asks_for_it() {
        let files = Arc::new(FakeSecretFiles::default());
        let names = SecretFileNames {
            path: PATH.into(),
            write_source: "credentials",
            log_prefix: "[test]",
            noun: "credentials",
        };
        let secrets = Arc::new(FakeSecretStore::with_tag("v11"));
        let vault = Arc::new(SecretVault::new(secrets.clone()));
        let file = EncryptedSecretFile::new(names, vault, files);
        let store: SiteCredentialStore<Token> =
            SiteCredentialStore::new(file, Arc::new(FixedClock(1234)));
        store.save(token("a", "kept")).await.unwrap();
        // On Linux a probe of the store came before it.
        let saved = secrets.encrypted();
        store.load().await;
        assert_eq!(secrets.encrypted(), saved, "a current one is left as it is");
        secrets.set(|state| state.should_re_encrypt = true);
        assert_eq!(store.load().await.len(), 1);
        let encrypted = secrets.encrypted();
        assert_eq!(encrypted.len(), saved.len() + 1);
        assert_eq!(encrypted.last(), saved.last());
    }

    #[tokio::test]
    async fn keeps_a_file_that_has_no_list_of_servers_before_it_replaces_it() {
        let (files, file, store) = rig();
        file.write(r#"{"sites":5}"#).await.unwrap();
        let before = files.text(PATH).unwrap();
        assert!(store.load().await.is_empty());
        store.save(token("a", "new")).await.unwrap();
        assert_eq!(files.text(&format!("{PATH}.unreadable-1234")), Some(before));
    }
}

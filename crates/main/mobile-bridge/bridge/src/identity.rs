//! This computer's keys for its phones: one for the encrypted conversations, one to sign the list of paired
//! phones with.
//!
//! They are made once and kept encrypted beside the settings. Without real encryption they are not kept at
//! all, unlike a saved sign-in.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::Timestamp;
use kangentic_analytics::outside::{Clock, Files};
use kangentic_boards_shared::error::{BoardError, DefectKind};
use kangentic_boards_shared::outside::SecretFiles;
use kangentic_boards_shared::shared::encrypted_secret_file::{
    EncryptedSecretFile, SecretFileNames,
};
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_protocol::crypto::CryptoError;
use kangentic_protocol::crypto::primitives::{
    Ed25519KeyPair, X25519KeyPair, bytes_to_hex, exact_length, hex_to_bytes,
};
use kangentic_protocol::crypto::random::RandomSource;
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_domain::missing_file::is_not_found;
use serde_json::{Value, json};

const IDENTITY_FILENAME: &str = "mobile-bridge-identity.json";

/// The keys. Printing them leaves the secret halves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeIdentity {
    pub static_key_pair: X25519KeyPair,
    pub master_signing_key_pair: Ed25519KeyPair,
    pub created_at: String,
}

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error(
        "Cannot create a mobile bridge identity: secure storage is unavailable (no Linux secret store, or safeStorage disabled). Refusing to persist an unprotected private key."
    )]
    NoSecureStorage,
    #[error(
        "Cannot create a mobile bridge identity: the existing identity file could not be read or moved aside. Refusing to overwrite it."
    )]
    CannotSetAside(#[source] io::Error),
    #[error(transparent)]
    Storage(#[from] BoardError),
    #[error(transparent)]
    Keys(#[from] CryptoError),
}

fn to_stored(identity: &BridgeIdentity) -> Value {
    json!({
        "staticSecretKeyHex": bytes_to_hex(&identity.static_key_pair.secret_key),
        "staticPublicKeyHex": bytes_to_hex(&identity.static_key_pair.public_key),
        "masterSigningSecretKeyHex": bytes_to_hex(&identity.master_signing_key_pair.secret_key),
        "masterSigningPublicKeyHex": bytes_to_hex(&identity.master_signing_key_pair.public_key),
        "createdAt": identity.created_at,
    })
}

/// `parseIdentity`. A key of another length is an error here, so the app makes new keys and every phone has to pair
/// again. The original loads such a key and fails at its first use. The app never writes one.
fn parse_identity(plaintext: &str) -> Result<Option<BridgeIdentity>, BoardError> {
    let stored = parse_json(plaintext).map_err(|error| BoardError::unreadable_json(&error))?;
    let text = |name: &str| stored.get(name).and_then(Value::as_str);
    if text("staticSecretKeyHex").is_none_or(str::is_empty) {
        return Ok(None);
    }
    let key = |name: &'static str| {
        let bytes = hex_to_bytes(text(name).unwrap_or_default());
        bytes
            .and_then(|bytes| exact_length(&bytes, name))
            .map_err(|error| BoardError::Defect {
                kind: DefectKind::Type,
                message: error.to_string(),
            })
    };
    Ok(Some(BridgeIdentity {
        static_key_pair: X25519KeyPair {
            secret_key: key("staticSecretKeyHex")?,
            public_key: key("staticPublicKeyHex")?,
        },
        master_signing_key_pair: Ed25519KeyPair {
            secret_key: key("masterSigningSecretKeyHex")?,
            public_key: key("masterSigningPublicKeyHex")?,
        },
        created_at: text("createdAt").unwrap_or_default().to_owned(),
    }))
}

/// What the keys are kept with.
#[derive(Clone)]
pub struct IdentityParts {
    /// `PATHS.configDir`
    pub config_folder: PathBuf,
    pub vault: Arc<SecretVault>,
    pub secret_files: Arc<dyn SecretFiles>,
    pub files: Arc<dyn Files>,
    pub random: Arc<dyn RandomSource>,
    pub clock: Arc<dyn Clock>,
}

/// The file the keys are in.
pub struct IdentityStore {
    file: EncryptedSecretFile,
    path: PathBuf,
    parts: IdentityParts,
}

impl IdentityStore {
    #[must_use]
    pub fn new(parts: IdentityParts) -> Self {
        let path = parts.config_folder.join(IDENTITY_FILENAME);
        let names = SecretFileNames {
            path: path.clone(),
            write_source: "mobile_bridge_identity",
            log_prefix: "[mobile-bridge/identity]",
            noun: "identity",
        };
        Self {
            file: EncryptedSecretFile::new(
                names,
                Arc::clone(&parts.vault),
                Arc::clone(&parts.secret_files),
            ),
            path,
            parts,
        }
    }

    /// `loadBridgeIdentity`: the keys, or `None` when there are none or they cannot be read.
    ///
    /// # Errors
    /// When the system's key store cannot say whether it is there.
    pub async fn load(&self) -> Result<Option<BridgeIdentity>, IdentityError> {
        let Some(read) = self.file.read(parse_identity).await else {
            return Ok(None);
        };
        if read.should_rewrite && self.parts.vault.is_genuine_encryption_available().await? {
            self.file.rewrite(&read).await;
        }
        Ok(Some(read.value))
    }

    /// `setAsideUnreadableIdentity`. The file is the only copy of the key every paired phone trusts, and what
    /// kept it from being read can pass, so new keys never take its place.
    fn set_aside_unreadable(&self) -> Result<(), IdentityError> {
        if !self.parts.secret_files.exists(&self.path) {
            return Ok(());
        }
        let name = format!(
            "mobile-bridge-identity.unreadable-{}.json",
            self.parts.clock.now()
        );
        let aside = self.path.parent().unwrap_or(Path::new("")).join(&name);
        match self.parts.files.rename(&self.path, &aside) {
            Ok(()) => {
                tracing::warn!(
                    "[mobile-bridge/identity] could not read the existing identity; moved it to {name}"
                );
                Ok(())
            }
            Err(error) if is_not_found(&error) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, "[mobile-bridge/identity] could not move the unreadable identity aside");
                Err(IdentityError::CannotSetAside(error))
            }
        }
    }

    /// `loadOrCreateBridgeIdentity`: the keys, new ones when there are none.
    ///
    /// # Errors
    /// When there is no real encryption to keep new keys with, or the old file cannot be moved away.
    pub async fn load_or_create(&self) -> Result<BridgeIdentity, IdentityError> {
        if let Some(existing) = self.load().await? {
            return Ok(existing);
        }
        if !self.parts.vault.is_genuine_encryption_available().await? {
            return Err(IdentityError::NoSecureStorage);
        }
        self.set_aside_unreadable()?;
        let random = &*self.parts.random;
        let now = Timestamp::from_millisecond(self.parts.clock.now()).unwrap_or_default();
        let identity = BridgeIdentity {
            static_key_pair: X25519KeyPair::generate(random)?,
            master_signing_key_pair: Ed25519KeyPair::generate(random)?,
            created_at: to_iso_string(now),
        };
        self.file.write(&to_stored(&identity).to_string()).await?;
        Ok(identity)
    }

    /// `clearBridgeIdentity`. A file that cannot be deleted stays, and only the log tells.
    pub fn clear(&self) {
        if let Err(error) = self.parts.secret_files.remove(&self.path) {
            tracing::warn!(%error, "[mobile-bridge/identity] failed to clear identity");
        }
    }
}

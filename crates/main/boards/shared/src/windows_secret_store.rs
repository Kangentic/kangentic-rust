//! Electron's `safeStorage` on Windows, so that each app reads what the other saved.
//!
//! The key is in `Local State` in the app's data folder, and only this Windows user can open it. A secret is
//! `v10`, 12 random bytes, and the text encrypted with AES-256-GCM. An empty text is an empty secret.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use aes_gcm::aead::{Aead as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_shared_domain::missing_file::is_not_found;
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::error::BoardError;
use crate::outside::{DecryptedText, SecretFiles, SecretStore, random_bytes};
use crate::shared::in_order::{blocking, lock};

const SECRET_TAG: &[u8] = b"v10";
const NONCE_BYTES: usize = 12;
/// What a key that Windows sealed starts with.
const KEY_TAG: &[u8] = b"DPAPI";

/// Held while a store reads its key or makes one, so that two stores of one folder never each make one.
static LOADING: Mutex<()> = Mutex::new(());

/// The secrets of this Windows user.
pub struct WindowsSecretStore {
    files: Arc<dyn SecretFiles>,
    key_file: PathBuf,
    cipher: OnceCell<Aes256Gcm>,
}

impl WindowsSecretStore {
    /// The store whose key is in this data folder. The first use makes the key when there is none.
    #[must_use]
    pub fn new(files: Arc<dyn SecretFiles>, data_folder: &std::path::Path) -> Self {
        Self {
            files,
            key_file: data_folder.join("Local State"),
            cipher: OnceCell::new(),
        }
    }

    async fn cipher(&self) -> Result<&Aes256Gcm, BoardError> {
        let load = async || {
            let (files, key_file) = (self.files.clone(), self.key_file.clone());
            let load = move || {
                let _loading = lock(&LOADING);
                load_key(&*files, &key_file)
            };
            let key = blocking(load).await??;
            Aes256Gcm::new_from_slice(&key).map_err(|_| unusable("has the wrong length"))
        };
        self.cipher.get_or_try_init(load).await
    }
}

#[async_trait]
impl SecretStore for WindowsSecretStore {
    fn is_ready(&self) -> bool {
        true
    }

    /// Electron says yes on Windows even when the key turns out to be unusable.
    async fn is_available(&self) -> bool {
        true
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        let cipher = self.cipher().await?;
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let nonce = random_bytes::<NONCE_BYTES>()?;
        let sealed = cipher
            .encrypt(&Nonce::from(nonce), text.as_bytes())
            .map_err(|_| BoardError::Other("the secret could not be encrypted".to_owned()))?;
        Ok([SECRET_TAG, &nonce, &sealed].concat())
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        let cipher = self.cipher().await?;
        let open = || {
            if bytes.is_empty() {
                return Some(Vec::new());
            }
            let (nonce, sealed) = bytes
                .strip_prefix(SECRET_TAG)?
                .split_at_checked(NONCE_BYTES)?;
            cipher.decrypt(&Nonce::try_from(nonce).ok()?, sealed).ok()
        };
        let text = open()
            .ok_or_else(|| BoardError::Other("the secret could not be decrypted".to_owned()))?;
        Ok(DecryptedText {
            text: String::from_utf8_lossy(&text).into_owned(),
            should_re_encrypt: false,
        })
    }
}

fn unusable(why: &str) -> BoardError {
    BoardError::Other(format!("the key of the saved secrets {why}"))
}

/// The key in the file, or a new one.
///
/// As in Electron, a key of another Windows user and a file that is no JSON are replaced, and a key without
/// its mark is left alone and refused. Unlike Electron, so is a file that cannot be read now: a new key
/// would make every saved secret unreadable.
fn load_key(files: &dyn SecretFiles, key_file: &std::path::Path) -> Result<Vec<u8>, BoardError> {
    let text = match files.read(key_file) {
        Ok(text) => text,
        Err(error) if is_not_found(&error) => String::new(),
        Err(_) => return Err(unusable("cannot be read now")),
    };
    // Electron reads past a byte order mark, which an editor can leave.
    let json = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
    let state = serde_json::from_str(json).ok().filter(Value::is_object);
    let mut state = state.unwrap_or_else(|| json!({}));
    if let Some(saved) = state["os_crypt"]["encrypted_key"].as_str() {
        let saved = STANDARD.decode(saved).unwrap_or_default();
        let sealed = saved
            .strip_prefix(KEY_TAG)
            .ok_or_else(|| unusable("is not one Windows sealed"))?;
        match dpapi::open(sealed) {
            Ok(key) => return Ok(key),
            Err(error) => tracing::warn!(
                code = error.code().0,
                "another user's key for the saved secrets, so there is a new one"
            ),
        }
    }
    let key = random_bytes::<32>()?;
    let sealed = dpapi::seal(&key).map_err(|_| unusable("could not be sealed"))?;
    if !state["os_crypt"].is_object() {
        state["os_crypt"] = json!({});
    }
    state["os_crypt"]["audit_enabled"] = json!(true);
    state["os_crypt"]["encrypted_key"] = json!(STANDARD.encode([KEY_TAG, &sealed].concat()));
    if files.write_json(key_file, &state, "secret_store_key") {
        Ok(key.to_vec())
    } else {
        // A secret encrypted with it could not be read after a restart.
        Err(unusable("could not be saved"))
    }
}

/// What Windows encrypts for one user.
mod dpapi {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_AUDIT, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
        CryptUnprotectData,
    };
    use windows::core::{Result, w};

    fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
        Ok(CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into()?,
            pbData: bytes.as_ptr().cast_mut(),
        })
    }

    /// Copies what Windows answered, and gives its memory back.
    ///
    /// # Safety
    ///
    /// `output` is what one of the two functions filled, and nobody has freed it.
    unsafe fn take(output: &CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if output.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: Windows filled `cbData` bytes at `pbData`, and they are this function's until it frees them.
        unsafe {
            let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(output.pbData.cast())));
            bytes
        }
    }

    pub(super) fn seal(bytes: &[u8]) -> Result<Vec<u8>> {
        let input = blob(bytes)?;
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` points at `bytes`, which Windows only reads, and `output` is a place to write to.
        // Both outlive the call. `take` runs once, and only after the call has filled `output`.
        unsafe {
            // The name and the flag are the ones Electron's keys have.
            CryptProtectData(
                &input,
                w!("Chromium"),
                None,
                None,
                None,
                CRYPTPROTECT_AUDIT,
                &mut output,
            )?;
            Ok(take(&output))
        }
    }

    pub(super) fn open(sealed: &[u8]) -> Result<Vec<u8>> {
        let input = blob(sealed)?;
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` points at `sealed`, which Windows only reads, and `output` is a place to write to.
        // Both outlive the call. `take` runs once, and only after the call has filled `output`.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?;
            Ok(take(&output))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::shared::secrets::SecretVault;
    use crate::testing::FakeSecretFiles;

    const KEY_FILE: &str = "/data/Local State";

    fn store(files: &Arc<FakeSecretFiles>) -> WindowsSecretStore {
        WindowsSecretStore::new(files.clone(), Path::new("/data"))
    }

    fn state(files: &FakeSecretFiles) -> Value {
        serde_json::from_str(&files.text(KEY_FILE).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn reads_its_secrets_after_a_restart() {
        let files = Arc::new(FakeSecretFiles::default());
        files.put(KEY_FILE, r#"{"browser":{"enabled_labs":[]}}"#);
        let first = store(&files);
        let mut secrets = Vec::new();
        for text in ["ghp_abc123", "", "caf\u{e9} \u{1f600}"] {
            let secret = first.encrypt(text).await.unwrap();
            assert_eq!(secret.is_empty(), text.is_empty());
            assert!(
                text.is_empty()
                    || (secret.starts_with(b"v10") && secret.len() == 3 + 12 + text.len() + 16)
            );
            secrets.push((text, secret));
        }
        // The same text is never the same secret.
        assert_ne!(first.encrypt("ghp_abc123").await.unwrap(), secrets[0].1);
        assert_eq!(files.writes(), ["secret_store_key"]);
        assert_eq!(state(&files)["browser"], json!({ "enabled_labs": [] }));
        let later = store(&files);
        for (text, secret) in &secrets {
            let opened = later.decrypt(secret).await.unwrap();
            assert_eq!(
                (opened.text.as_str(), opened.should_re_encrypt),
                (*text, false)
            );
        }
        assert_eq!(files.writes().len(), 1);
        let mut changed = secrets[0].1.clone();
        *changed.last_mut().unwrap() ^= 1;
        for broken in [
            &changed[..],
            b"v10",
            b"v11aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            b"x",
        ] {
            assert!(later.decrypt(broken).await.is_err());
        }
    }

    /// What Electron 45 was seen to do with each of these files.
    #[tokio::test]
    async fn replaces_a_key_it_cannot_open_but_not_one_it_does_not_know() {
        let foreign = STANDARD.encode([KEY_TAG, &[7; 230]].concat());
        let foreign = json!({ "os_crypt": { "encrypted_key": foreign } }).to_string();
        for replaced in [foreign.as_str(), "not json", "{}", "[]"] {
            let files = Arc::new(FakeSecretFiles::default());
            files.put(KEY_FILE, replaced);
            let secret = store(&files).encrypt("token").await.unwrap();
            assert_eq!(store(&files).decrypt(&secret).await.unwrap().text, "token");
            assert_eq!(state(&files)["os_crypt"]["audit_enabled"], true);
        }
        let files = Arc::new(FakeSecretFiles::default());
        let unknown =
            json!({ "os_crypt": { "encrypted_key": STANDARD.encode([7; 200]) } }).to_string();
        files.put(KEY_FILE, &unknown);
        assert!(store(&files).is_available().await);
        assert!(store(&files).encrypt("token").await.is_err());
        assert_eq!(files.text(KEY_FILE).unwrap(), unknown);
    }

    #[tokio::test]
    async fn keeps_the_key_of_a_file_it_can_read_later_or_past_its_mark() {
        let files = Arc::new(FakeSecretFiles::default());
        let secret = store(&files).encrypt("token").await.unwrap();
        let marked = format!("\u{FEFF}{}", files.text(KEY_FILE).unwrap());
        files.put(KEY_FILE, &marked);
        assert_eq!(store(&files).decrypt(&secret).await.unwrap().text, "token");
        for stop_reads in [FakeSecretFiles::lose_share, FakeSecretFiles::refuse_reads] {
            stop_reads(&files);
            assert!(store(&files).encrypt("token").await.is_err());
            assert_eq!(files.text(KEY_FILE).unwrap(), marked);
            assert_eq!(files.writes().len(), 1);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn two_stores_of_one_folder_make_one_key() {
        for _ in 0..20 {
            let files = Arc::new(FakeSecretFiles::default());
            let encrypting = [store(&files), store(&files)]
                .map(|store| tokio::spawn(async move { store.encrypt("token").await.unwrap() }));
            for secret in encrypting {
                let secret = secret.await.unwrap();
                assert_eq!(store(&files).decrypt(&secret).await.unwrap().text, "token");
            }
            assert_eq!(files.writes().len(), 1);
        }
    }

    /// A new key makes every saved sign-in unreadable, so the log says why there is one.
    #[test]
    fn says_in_the_log_why_there_is_a_new_key() {
        let foreign = STANDARD.encode([KEY_TAG, &[7; 230]].concat());
        let files = FakeSecretFiles::default();
        files.put(
            KEY_FILE,
            &json!({ "os_crypt": { "encrypted_key": foreign } }).to_string(),
        );
        let log = kangentic_port_fixtures::Log::listen();
        let key = load_key(&files, Path::new(KEY_FILE)).unwrap();
        let saved = state(&files)["os_crypt"]["encrypted_key"].to_string();
        let named = ["WARN", "another user's key for the saved secrets", "code="];
        log.assert_says(&named, &[&foreign, &saved, &STANDARD.encode(&key)]);
    }

    #[tokio::test]
    async fn encrypts_nothing_with_a_key_that_is_not_saved() {
        let files = Arc::new(FakeSecretFiles::default());
        files.refuse_writes();
        assert!(store(&files).encrypt("token").await.is_err());
    }

    #[tokio::test]
    async fn is_a_store_the_sign_ins_can_use() {
        let files = Arc::new(FakeSecretFiles::default());
        let vault = SecretVault::new(Arc::new(store(&files)));
        assert_eq!(vault.is_genuine_encryption_available().await, Ok(true));
        let secret = vault.encrypt("ghp_abc123").await.unwrap();
        assert!(secret.starts_with("edjEw"));
        assert_eq!(
            vault.decrypt(&secret).await.unwrap().plaintext,
            "ghp_abc123"
        );
    }
}

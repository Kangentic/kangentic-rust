//! The cases of `identity.test.ts`. Keys are random, so nothing here is recorded.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use serde_json::{Value, json};

use crate::identity::{IdentityError, IdentityParts, IdentityStore};
use crate::testing::{CountingRandom, FakeSecretStore, FixedDate, MemoryDisk, NOW};

const PATH: &str = "/config/mobile-bridge-identity.json";

fn store(disk: &Arc<MemoryDisk>, secrets: FakeSecretStore) -> (IdentityStore, Arc<SecretVault>) {
    let vault = Arc::new(SecretVault::new(Arc::new(secrets)));
    let store = IdentityStore::new(IdentityParts {
        config_folder: PathBuf::from("/config"),
        vault: Arc::clone(&vault),
        secret_files: disk.clone(),
        files: disk.clone(),
        random: Arc::new(CountingRandom::default()),
        clock: FixedDate::now(),
    });
    (store, vault)
}

fn stored(secret: &str) -> Value {
    json!({
        "staticSecretKeyHex": secret,
        "staticPublicKeyHex": "22".repeat(32),
        "masterSigningSecretKeyHex": "33".repeat(32),
        "masterSigningPublicKeyHex": "44".repeat(32),
        "createdAt": "2026-01-01T00:00:00.000Z",
    })
}

/// The file with this text in it, encrypted.
async fn envelope(text: &str) -> String {
    let vault = SecretVault::new(Arc::new(FakeSecretStore::default()));
    json!({ "encrypted": vault.encrypt(text).await.unwrap() }).to_string()
}

async fn disk_with(text: &str) -> Arc<MemoryDisk> {
    MemoryDisk::with(&BTreeMap::from([(PATH.to_owned(), envelope(text).await)]))
}

fn wrote(disk: &MemoryDisk) -> usize {
    disk.writes.lock().unwrap().len()
}

#[tokio::test]
async fn a_file_that_holds_no_identity_loads_as_none() {
    let mut files = vec![None, Some("not-valid-json".to_owned())];
    files.push(Some(json!({ "someOtherKey": "value" }).to_string()));
    let mut no_secret = stored("");
    files.push(Some(envelope(&no_secret.to_string()).await));
    no_secret
        .as_object_mut()
        .unwrap()
        .remove("staticSecretKeyHex");
    files.push(Some(envelope(&no_secret.to_string()).await));
    files.push(Some(envelope("not json").await));
    files.push(Some(envelope(&stored("zz").to_string()).await));
    for file in files {
        let disk = Arc::new(MemoryDisk::default());
        if let Some(text) = &file {
            disk.put(PATH, text);
        }
        let (store, _) = store(&disk, FakeSecretStore::default());
        assert_eq!(store.load().await.unwrap(), None, "{file:?}");
        assert_eq!(wrote(&disk), 0);
    }
}

#[tokio::test]
async fn reads_an_identity_without_writing_it_again() {
    let disk = disk_with(&stored(&"11".repeat(32)).to_string()).await;
    let (store, _) = store(&disk, FakeSecretStore::default());
    let identity = store.load().await.unwrap().unwrap();
    assert_eq!(identity.static_key_pair.secret_key, [0x11; 32]);
    assert_eq!(identity.static_key_pair.public_key, [0x22; 32]);
    assert_eq!(identity.master_signing_key_pair.secret_key, [0x33; 32]);
    assert_eq!(identity.master_signing_key_pair.public_key, [0x44; 32]);
    assert_eq!(identity.created_at, "2026-01-01T00:00:00.000Z");
    assert_eq!(wrote(&disk), 0);
}

#[tokio::test]
async fn encrypts_an_identity_again_when_the_key_is_old() {
    let disk = disk_with(&stored(&"11".repeat(32)).to_string()).await;
    let secrets = FakeSecretStore {
        should_re_encrypt: true,
        ..FakeSecretStore::default()
    };
    let (store, _) = store(&disk, secrets);
    assert!(store.load().await.unwrap().is_some());
    assert_eq!(*disk.writes.lock().unwrap(), ["mobile_bridge_identity"]);
}

/// A computer with no encryption wrote it. It is encrypted as soon as that is possible.
#[tokio::test]
async fn an_identity_in_plain_text_is_written_again_only_with_encryption() {
    let without = || FakeSecretStore {
        available: false,
        ..FakeSecretStore::default()
    };
    let text = stored(&"11".repeat(32)).to_string();
    let plain = SecretVault::new(Arc::new(without()))
        .encrypt(&text)
        .await
        .unwrap();
    assert!(plain.starts_with('p'));
    for (secrets, writes) in [(without(), 0), (FakeSecretStore::default(), 1)] {
        let disk = Arc::new(MemoryDisk::default());
        disk.put(PATH, &json!({ "encrypted": plain }).to_string());
        let (store, _) = store(&disk, secrets);
        let identity = store.load().await.unwrap().unwrap();
        assert_eq!(identity.static_key_pair.secret_key, [0x11; 32]);
        assert_eq!(wrote(&disk), writes);
    }
}

#[tokio::test]
async fn an_old_identity_never_takes_the_place_of_a_change_made_meanwhile() {
    for change in [
        None,
        Some(envelope(&stored(&"55".repeat(32)).to_string()).await),
    ] {
        let disk = disk_with(&stored(&"11".repeat(32)).to_string()).await;
        let changed = Arc::clone(&disk);
        let secrets = FakeSecretStore {
            should_re_encrypt: true,
            on_encrypt: Some(Box::new(move || match &change {
                None => changed.delete(PATH),
                Some(text) => changed.put(PATH, text),
            })),
            ..FakeSecretStore::default()
        };
        let (store, _) = store(&disk, secrets);
        let identity = store.load().await.unwrap().unwrap();
        assert_eq!(identity.static_key_pair.secret_key, [0x11; 32]);
        assert_eq!(wrote(&disk), 0);
    }
}

#[tokio::test]
async fn makes_an_identity_once_and_reads_it_back() {
    let disk = Arc::new(MemoryDisk::default());
    let (store, vault) = store(&disk, FakeSecretStore::default());
    let created = store.load_or_create().await.unwrap();
    assert_eq!(created.created_at, "2026-03-04T05:06:07.089Z");
    assert_eq!(wrote(&disk), 1);
    assert_eq!(store.load_or_create().await.unwrap(), created);
    assert_eq!(wrote(&disk), 1);

    let file: Value = serde_json::from_str(&disk.files()[PATH]).unwrap();
    let plaintext = vault
        .decrypt(file["encrypted"].as_str().unwrap())
        .await
        .unwrap();
    let written: Value = serde_json::from_str(&plaintext.plaintext).unwrap();
    // The members and their order are those of `toStored`.
    let names: Vec<&String> = written.as_object().unwrap().keys().collect();
    let expected = stored("");
    let expected: Vec<&String> = expected.as_object().unwrap().keys().collect();
    assert_eq!(names, expected);
    let secret_key = bytes_to_hex(&created.static_key_pair.secret_key);
    assert_eq!(written["staticSecretKeyHex"], secret_key);
}

#[tokio::test]
async fn never_keeps_an_identity_without_encryption() {
    let disk = Arc::new(MemoryDisk::default());
    let secrets = FakeSecretStore {
        available: false,
        ..FakeSecretStore::default()
    };
    let (store, _) = store(&disk, secrets);
    let error = store.load_or_create().await.unwrap_err();
    assert!(matches!(error, IdentityError::NoSecureStorage));
    assert!(error.to_string().contains("secure storage is unavailable"));
    assert!(disk.files().is_empty());
}

fn unreadable() -> FakeSecretStore {
    FakeSecretStore {
        decrypts: false,
        ..FakeSecretStore::default()
    }
}

#[tokio::test]
async fn moves_an_identity_it_cannot_read_aside() {
    let disk = disk_with(&stored(&"11".repeat(32)).to_string()).await;
    let old = disk.files()[PATH].clone();
    let (store, _) = store(&disk, unreadable());
    store.load_or_create().await.unwrap();
    let files = disk.files();
    let aside = format!("/config/mobile-bridge-identity.unreadable-{NOW}.json");
    assert_eq!(files[&aside], old);
    assert_ne!(files[PATH], old);
}

#[tokio::test]
async fn makes_no_identity_when_the_old_one_cannot_be_moved() {
    let disk = disk_with(&stored(&"11".repeat(32)).to_string()).await;
    let before = disk.files();
    *disk.rename_fails.lock().unwrap() = Some(io::ErrorKind::ResourceBusy);
    let (store, _) = store(&disk, unreadable());
    let error = store.load_or_create().await.unwrap_err();
    assert!(matches!(error, IdentityError::CannotSetAside(_)));
    assert!(error.to_string().ends_with("Refusing to overwrite it."));
    assert_eq!(disk.files(), before);

    // Somebody else took it away in between, so nothing is left to keep.
    *disk.rename_fails.lock().unwrap() = Some(io::ErrorKind::NotFound);
    store.load_or_create().await.unwrap();
}

#[tokio::test]
async fn clearing_deletes_the_file_and_never_fails() {
    let disk = disk_with("{}").await;
    let (store, _) = store(&disk, FakeSecretStore::default());
    *disk.remove_fails.lock().unwrap() = Some(io::ErrorKind::ResourceBusy);
    store.clear();
    assert_eq!(disk.files().len(), 1);
    *disk.remove_fails.lock().unwrap() = None;
    store.clear();
    assert!(disk.files().is_empty());
}

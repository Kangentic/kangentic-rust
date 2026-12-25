//! Fakes for what the crate reaches outside for.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_activity_tracking::Timers;
use kangentic_analytics_push::mobile_bridge::push::registration_store::GuardedWrites;
use kangentic_analytics_push::mobile_bridge::report::{BridgeReport, BridgeReports, system_code};
use kangentic_analytics_push::outside::{Clock, Files};
use kangentic_boards_github_linear::error::BoardError;
use kangentic_boards_github_linear::outside::{DecryptedText, SecretFiles, SecretStore};
use kangentic_mobile_protocol::crypto::primitives::{Ed25519KeyPair, X25519KeyPair};
use kangentic_mobile_protocol::crypto::random::{RandomError, RandomSource};
use kangentic_port_fixtures::Case;
use serde_json::{Value, json};

use crate::identity::BridgeIdentity;

pub(crate) fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// The keys the recorder uses.
pub(crate) fn identity() -> BridgeIdentity {
    BridgeIdentity {
        static_key_pair: X25519KeyPair {
            secret_key: [1; 32],
            public_key: [2; 32],
        },
        master_signing_key_pair: Ed25519KeyPair::from_secret_key([7; 32]),
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
    }
}

/// Files in memory. A backslash in a path counts as a slash.
#[derive(Default)]
pub(crate) struct MemoryDisk {
    files: Mutex<BTreeMap<String, String>>,
    /// Every write that was guarded: its source.
    pub(crate) writes: Mutex<Vec<String>>,
    /// Every write that was not tried, as the recorder notes it.
    pub(crate) failures: Mutex<Vec<Value>>,
    /// What a move fails with.
    pub(crate) rename_fails: Mutex<Option<io::ErrorKind>>,
    pub(crate) remove_fails: Mutex<Option<io::ErrorKind>>,
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn failing(kind: &Mutex<Option<io::ErrorKind>>) -> io::Result<()> {
    kind.lock().unwrap().map_or(Ok(()), |kind| Err(kind.into()))
}

impl MemoryDisk {
    pub(crate) fn with(files: &BTreeMap<String, String>) -> Arc<Self> {
        Arc::new(Self {
            files: Mutex::new(files.clone()),
            ..Self::default()
        })
    }

    pub(crate) fn files(&self) -> BTreeMap<String, String> {
        self.files.lock().unwrap().clone()
    }

    pub(crate) fn put(&self, path: &str, text: &str) {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_owned(), text.to_owned());
    }

    pub(crate) fn delete(&self, path: &str) {
        self.files.lock().unwrap().remove(path);
    }

    fn text(&self, path: &Path) -> io::Result<String> {
        let files = self.files.lock().unwrap();
        let path = key(path);
        if let Some(text) = files.get(&path) {
            return Ok(text.clone());
        }
        let is_folder = files.keys().any(|file| file.starts_with(&format!("{path}/")));
        Err(if is_folder {
            io::ErrorKind::IsADirectory.into()
        } else {
            io::ErrorKind::NotFound.into()
        })
    }
}

impl Files for MemoryDisk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.text(path).map(String::into_bytes)
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        self.put(&key(path), text);
        Ok(())
    }

    fn create_folder(&self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        failing(&self.rename_fails)?;
        let text = self.text(from)?;
        self.delete(&key(from));
        self.put(&key(to), &text);
        Ok(())
    }
}

impl GuardedWrites for MemoryDisk {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) {
        self.writes.lock().unwrap().push(source.to_owned());
        let text = serde_json::to_string_pretty(value).unwrap();
        self.put(&key(path), &format!("{text}\n"));
    }

    fn report_failure(&self, error: &io::Error, source: &'static str, stage: &'static str) {
        self.failures.lock().unwrap().push(json!({
            "code": system_code(error),
            "source": source,
            "tags": { "stage": stage },
        }));
    }
}

impl SecretFiles for MemoryDisk {
    fn exists(&self, path: &Path) -> bool {
        self.text(path).is_ok()
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        self.text(path)
    }

    fn write_json(&self, path: &Path, value: &Value, source: &str) -> bool {
        self.writes.lock().unwrap().push(source.to_owned());
        self.put(&key(path), &value.to_string());
        true
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        let text = self.text(from)?;
        self.put(&key(to), &text);
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        failing(&self.remove_fails)?;
        self.delete(&key(path));
        Ok(())
    }
}

/// Keeps reports as the recorder writes them.
#[derive(Default)]
pub(crate) struct KeptReports(Mutex<Vec<Value>>);

impl KeptReports {
    pub(crate) fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }
}

impl BridgeReports for KeptReports {
    fn report(&self, report: BridgeReport) {
        let tags: Value = report
            .tags
            .iter()
            .map(|(name, tag)| (*name, tag.as_str()))
            .collect();
        self.0
            .lock()
            .unwrap()
            .push(json!({ "name": report.failure.name, "tags": tags }));
    }
}

/// 2026-03-04T05:06:07.089Z, the recorder's.
pub(crate) const NOW: i64 = 1_772_600_767_089;

/// A date that stands still until a test moves it.
pub(crate) struct FixedDate(pub(crate) AtomicI64);

impl FixedDate {
    pub(crate) fn now() -> Arc<Self> {
        Arc::new(Self(AtomicI64::new(NOW)))
    }
}

impl Clock for FixedDate {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Counts up, so every key it makes is another one.
#[derive(Default)]
pub(crate) struct CountingRandom(AtomicU8);

impl RandomSource for CountingRandom {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        bytes.fill(self.0.fetch_add(1, Ordering::SeqCst) + 1);
        Ok(())
    }
}

/// The app's clock and timers, moved by hand.
#[derive(Default)]
pub(crate) struct ManualClock(Cell<Duration>);

impl kangentic_activity_tracking::Clock for ManualClock {
    fn now_ms(&self) -> f64 {
        self.0.get().as_secs_f64() * 1000.0
    }

    fn elapsed(&self) -> Duration {
        self.0.get()
    }
}

impl ManualClock {
    pub(crate) fn with_timers() -> (Rc<Self>, Rc<Timers>) {
        let clock = Rc::new(Self::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        (clock, timers)
    }

    /// Lets the time pass, and stops at each timer on the way.
    pub(crate) fn advance(&self, timers: &Timers, milliseconds: u64) {
        let end = self.0.get() + Duration::from_millis(milliseconds);
        while let Some(deadline) = timers.next_deadline().filter(|deadline| *deadline <= end) {
            self.0.set(deadline.max(self.0.get()));
            timers.run_due();
        }
        self.0.set(end);
    }

    /// Lets the time pass while the thread is held up, so no timer runs.
    pub(crate) fn block(&self, milliseconds: u64) {
        self.0.set(self.0.get() + Duration::from_millis(milliseconds));
    }
}

/// A key store that writes the text after its tag, as the one in `identity.test.ts` does.
pub(crate) struct FakeSecretStore {
    pub(crate) available: bool,
    pub(crate) decrypts: bool,
    pub(crate) should_re_encrypt: bool,
    /// Runs while a text is encrypted.
    pub(crate) on_encrypt: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Default for FakeSecretStore {
    fn default() -> Self {
        Self {
            available: true,
            decrypts: true,
            should_re_encrypt: false,
            on_encrypt: None,
        }
    }
}

const TAG: &str = "v11:";

#[async_trait]
impl SecretStore for FakeSecretStore {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        self.available
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        if let Some(on_encrypt) = &self.on_encrypt {
            on_encrypt();
        }
        Ok(format!("{TAG}{text}").into_bytes())
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        let text = String::from_utf8_lossy(bytes);
        match text.strip_prefix(TAG) {
            Some(text) if self.decrypts => Ok(DecryptedText {
                text: text.to_owned(),
                should_re_encrypt: self.should_re_encrypt,
            }),
            _ => Err(BoardError::Other("the key is not available".to_owned())),
        }
    }
}

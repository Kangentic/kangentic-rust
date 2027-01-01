//! Fakes for what the crate reaches outside for.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::Timers;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::outside::{Clock, Files};
use kangentic_automations::app::ErrorFacts;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{DecryptedText, SecretFiles, SecretStore};
use kangentic_mobile_bridge_relay::push::registration_store::GuardedWrites;
use kangentic_mobile_bridge_relay::report::{BridgeReport, BridgeReports, system_code};
use kangentic_mobile_bridge_relay::transport::relay_client::RelayClientError;
use kangentic_mobile_bridge_relay::uploads::files::UploadFiles;
use kangentic_port_fixtures::Case;
use kangentic_protocol::capabilities::verbs::CapabilitySet;
use kangentic_protocol::crypto::primitives::{Ed25519KeyPair, X25519KeyPair};
use kangentic_protocol::crypto::random::{RandomError, RandomSource, SystemRandom};
use kangentic_protocol::transport::{
    Connecting, FrameListener, StateListener, Transport, TransportError, TransportState,
    Unsubscribe,
};
use kangentic_retrieval_index::worker::calls::CallError;
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Background;
use serde_json::{Map, Value, json};

use crate::identity::BridgeIdentity;
use crate::session::bridge_session::{BridgeSession, BridgeSessionParts, SessionTransport};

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
    pub(crate) read_fails: Mutex<Option<io::ErrorKind>>,
    /// The network share that holds the files does not answer.
    pub(crate) lost_share: AtomicBool,
    /// Runs before the next guarded write, on the thread that writes.
    pub(crate) before_write: Mutex<Option<Box<dyn FnOnce() + Send>>>,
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
        failing(&self.read_fails)?;
        if self.lost_share.load(Ordering::Relaxed) {
            // ERROR_BAD_NETPATH of Windows
            return Err(io::Error::from_raw_os_error(53));
        }
        let files = self.files.lock().unwrap();
        let path = key(path);
        if let Some(text) = files.get(&path) {
            return Ok(text.clone());
        }
        let is_folder = files
            .keys()
            .any(|file| file.starts_with(&format!("{path}/")));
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

impl UploadFiles for MemoryDisk {
    fn names_in(&self, _folder: &Path) -> io::Result<Vec<String>> {
        panic!("only the sweep of old uploads reads a folder")
    }

    fn write_at(&self, path: &Path, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let mut text = self.text(path)?;
        text.truncate(usize::try_from(offset).unwrap());
        text.push_str(str::from_utf8(bytes).unwrap());
        self.put(&key(path), &text);
        Ok(())
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        let inside = format!("{}/", key(folder));
        self.files
            .lock()
            .unwrap()
            .retain(|path, _| !path.starts_with(&inside));
        Ok(())
    }
}

impl GuardedWrites for MemoryDisk {
    fn write_json(&self, path: &Path, value: &Value, source: &'static str) {
        let before = self.before_write.lock().unwrap().take();
        if let Some(before) = before {
            before();
        }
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

/// What happened, each entry with its time. Reports come from any thread, so any can write in it.
#[derive(Default)]
pub(crate) struct Log {
    now: Mutex<u64>,
    entries: Mutex<Vec<Value>>,
}

impl Log {
    pub(crate) fn now(&self) -> u64 {
        *self.now.lock().unwrap()
    }

    pub(crate) fn pass(&self, milliseconds: u64) {
        *self.now.lock().unwrap() += milliseconds;
    }

    pub(crate) fn note(&self, entry: Value) {
        let mut noted = Map::from_iter([("at".to_owned(), json!(self.now()))]);
        let Value::Object(entry) = entry else {
            panic!("an entry is an object")
        };
        noted.extend(entry);
        self.entries.lock().unwrap().push(noted.into());
    }

    pub(crate) fn entries(&self) -> Vec<Value> {
        self.entries.lock().unwrap().clone()
    }
}

impl BridgeReports for Log {
    fn report(&self, report: BridgeReport) {
        let tags: Value = report.tags.into_iter().collect();
        self.note(json!({ "report": report.failure.name, "tags": tags }));
    }
}

/// The recorder names every other failure itself.
pub(crate) struct PlainFacts;

impl ErrorFacts for PlainFacts {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        if let Some(CallError::Failed(failure)) = error.downcast_ref() {
            return Caught::named(failure.name.as_deref().unwrap_or("Error"), &failure.message);
        }
        // A key store that is gone fails like a database that is gone.
        if let Some(BoardError::Other(message)) = error.downcast_ref() {
            return Caught::named("TypeError", message);
        }
        if let Some(WorkflowError::App(error)) = error.downcast_ref()
            && let Some(caught) = error.downcast_ref::<Caught>()
        {
            return caught.clone();
        }
        if error.is::<RelayClientError>() || error.is::<io::Error>() {
            return Caught::named("Error", &error.to_string());
        }
        panic!("nobody told the test of {error}")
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

/// Work in the background, which goes on when the test says so.
#[derive(Default)]
pub(crate) struct TestBackground(RefCell<Vec<LocalBoxFuture<'static, ()>>>);

impl Background for TestBackground {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.0.borrow_mut().push(work);
    }
}

impl TestBackground {
    /// Takes each piece of work as far as it gets.
    pub(crate) fn run(&self) {
        let mut context = Context::from_waker(Waker::noop());
        let mut waiting = Vec::new();
        for mut work in self.0.take() {
            if work.poll_unpin(&mut context).is_pending() {
                waiting.push(work);
            }
        }
        // What was started meanwhile comes after.
        waiting.extend(self.0.take());
        self.0.replace(waiting);
    }
}

/// The app's clock and timers, moved by hand.
#[derive(Default)]
pub(crate) struct ManualClock {
    elapsed: Cell<Duration>,
    /// The timers do not count it.
    slept: Cell<Duration>,
}

impl kangentic_activity_tracking::Clock for ManualClock {
    fn now_ms(&self) -> f64 {
        (self.elapsed.get() + self.slept.get()).as_secs_f64() * 1000.0
    }

    fn elapsed(&self) -> Duration {
        self.elapsed.get()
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
        let end = self.elapsed.get() + Duration::from_millis(milliseconds);
        while let Some(deadline) = timers.next_deadline().filter(|deadline| *deadline <= end) {
            self.elapsed.set(deadline.max(self.elapsed.get()));
            timers.run_due();
        }
        self.elapsed.set(end);
    }

    /// Lets the time pass while the thread is held up, so no timer runs.
    pub(crate) fn block(&self, milliseconds: u64) {
        self.elapsed
            .set(self.elapsed.get() + Duration::from_millis(milliseconds));
    }

    /// The computer sleeps: the date moves on, and the timers stand still.
    pub(crate) fn sleep(&self, milliseconds: u64) {
        self.slept
            .set(self.slept.get() + Duration::from_millis(milliseconds));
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

/// A connection that was never made.
#[derive(Default)]
pub(crate) struct StillTransport(Mutex<Option<String>>);

impl StillTransport {
    /// Names the dial.
    pub(crate) fn dial(&self, id: Option<&str>) {
        *self.0.lock().unwrap() = id.map(str::to_owned);
    }
}

impl Transport for StillTransport {
    fn state(&self) -> TransportState {
        TransportState::Idle
    }

    fn connect(&self) -> Connecting<'_> {
        Box::pin(async { Ok(()) })
    }

    fn send(&self, _frame: &[u8]) -> Result<(), TransportError> {
        Err("not connected".into())
    }

    fn close(&self) {}

    fn on_frame(&self, _listener: FrameListener) -> Unsubscribe {
        Box::new(|| {})
    }

    fn on_state_change(&self, _listener: StateListener) -> Unsubscribe {
        Box::new(|| {})
    }
}

impl SessionTransport for StillTransport {
    fn current_dial_id(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }

    fn relay_ping_age_ms(&self) -> Option<i64> {
        None
    }

    fn buffered_amount(&self) -> usize {
        0
    }

    fn redial(&self, _reason: &str) {}
}

/// The session of `phone-1`, which may do what is named here.
pub(crate) fn session_over(
    transport: Arc<dyn SessionTransport>,
    granted: &[&str],
) -> Rc<BridgeSession> {
    let (_, timers) = ManualClock::with_timers();
    BridgeSession::new(BridgeSessionParts {
        device_id: "phone-1".to_owned(),
        static_key_pair: identity().static_key_pair,
        remote_static_public_key: [3; 32],
        capabilities: CapabilitySet::from_names(granted),
        transport,
        on_event: Rc::new(|_, _| {}),
        timers,
        background: Rc::new(TestBackground::default()),
        random: Arc::new(SystemRandom),
        reports: Arc::new(KeptReports::default()),
    })
}

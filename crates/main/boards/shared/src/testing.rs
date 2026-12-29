//! Stand-ins for the outside, for the tests.

use std::collections::{HashMap, VecDeque};
use std::io::{Error, ErrorKind};
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::error::{BoardError, NetworkFailure};
use crate::outside::{
    Browser, Clock, CommandOutput, CommandRequest, Commands, DecryptedText, Http, HttpRequest,
    HttpResponse, SecretFiles, SecretStore,
};
use crate::shared::reports::{HandledReport, Reporter};
use crate::shared::secrets::SecretVault;
use crate::shared::service_parts::ServiceParts;
use crate::shared::unclassified_defect::DefectReports;

/// A clock that stands still, in UTC.
pub(crate) struct FixedClock(pub(crate) i64);

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.0
    }

    fn zone(&self) -> TimeZone {
        TimeZone::UTC
    }
}

/// A network with the answers a test gives it, in order.
#[derive(Default)]
pub(crate) struct FakeHttp {
    answers: Mutex<VecDeque<Result<HttpResponse, NetworkFailure>>>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl FakeHttp {
    pub(crate) fn answering(answers: impl IntoIterator<Item = HttpResponse>) -> Self {
        Self::with(answers.into_iter().map(Ok))
    }

    pub(crate) fn with(
        answers: impl IntoIterator<Item = Result<HttpResponse, NetworkFailure>>,
    ) -> Self {
        Self {
            answers: Mutex::new(answers.into_iter().collect()),
            requests: Mutex::default(),
        }
    }

    pub(crate) fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl Http for FakeHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        self.requests.lock().unwrap().push(request);
        let answer = self.answers.lock().unwrap().pop_front();
        // So that a second request at once is asked too, as it is on a real network.
        tokio::task::yield_now().await;
        answer.expect("the test gave no answer for this request")
    }
}

/// Programs with the answers a test gives them, in order. The last one stays.
#[derive(Default)]
pub(crate) struct FakeCommands {
    pub(crate) missing: bool,
    pub(crate) environment: Vec<(String, String)>,
    pub(crate) answers: Mutex<VecDeque<Result<CommandOutput, BoardError>>>,
    pub(crate) requests: Mutex<Vec<CommandRequest>>,
    pub(crate) searches: Mutex<u32>,
}

#[async_trait]
impl Commands for FakeCommands {
    async fn find(&self, name: &str) -> Option<String> {
        *self.searches.lock().unwrap() += 1;
        // A search takes a while, so that two callers at once really overlap.
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        (!self.missing).then(|| format!("/usr/bin/{name}"))
    }

    fn environment(&self) -> Vec<(String, String)> {
        self.environment.clone()
    }

    async fn run(&self, request: CommandRequest) -> Result<CommandOutput, BoardError> {
        self.requests.lock().unwrap().push(request);
        let mut answers = self.answers.lock().unwrap();
        if answers.len() > 1 {
            answers.pop_front().unwrap()
        } else {
            answers.front().cloned().unwrap()
        }
    }
}

/// A browser that only notes what it opens.
#[derive(Default)]
pub(crate) struct FakeBrowser {
    opened: Mutex<Vec<String>>,
    missing: bool,
}

impl FakeBrowser {
    pub(crate) fn missing() -> Self {
        Self {
            missing: true,
            ..Self::default()
        }
    }

    pub(crate) fn opened(&self) -> Vec<String> {
        self.opened.lock().unwrap().clone()
    }
}

#[async_trait]
impl Browser for FakeBrowser {
    async fn open(&self, url: &str) -> Result<(), BoardError> {
        if self.missing {
            return Err(BoardError::Other("no handler".to_owned()));
        }
        self.opened.lock().unwrap().push(url.to_owned());
        Ok(())
    }
}

/// How a [`FakeSecretStore`] behaves.
pub(crate) struct SecretStoreState {
    pub(crate) ready: bool,
    pub(crate) available: bool,
    pub(crate) should_re_encrypt: bool,
    pub(crate) fail_next_encrypt: bool,
    tag: &'static str,
    encrypted: Vec<String>,
}

/// A secret store that writes the text after its tag, as the one in `boards-auth.test.ts` does.
pub(crate) struct FakeSecretStore(Mutex<SecretStoreState>);

impl FakeSecretStore {
    pub(crate) fn with_tag(tag: &'static str) -> Self {
        Self(Mutex::new(SecretStoreState {
            ready: true,
            available: true,
            should_re_encrypt: false,
            fail_next_encrypt: false,
            tag,
            encrypted: Vec::new(),
        }))
    }

    pub(crate) fn set(&self, change: impl FnOnce(&mut SecretStoreState)) {
        change(&mut self.0.lock().unwrap());
    }

    /// Every text it was asked to encrypt.
    pub(crate) fn encrypted(&self) -> Vec<String> {
        self.0.lock().unwrap().encrypted.clone()
    }
}

#[async_trait]
impl SecretStore for FakeSecretStore {
    fn is_ready(&self) -> bool {
        self.0.lock().unwrap().ready
    }

    async fn is_available(&self) -> bool {
        self.0.lock().unwrap().available
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        // So that two callers at once really overlap.
        tokio::task::yield_now().await;
        let mut state = self.0.lock().unwrap();
        state.encrypted.push(text.to_owned());
        if std::mem::take(&mut state.fail_next_encrypt) {
            return Err(BoardError::Other(
                "the secret store is not reachable".to_owned(),
            ));
        }
        Ok(format!("{}:{text}", state.tag).into_bytes())
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        let text = String::from_utf8_lossy(bytes);
        let (tag, text) = text.split_once(':').unwrap_or_default();
        if !tag.starts_with('v') {
            return Err(BoardError::Other("invalid ciphertext".to_owned()));
        }
        Ok(DecryptedText {
            text: text.to_owned(),
            should_re_encrypt: self.0.lock().unwrap().should_re_encrypt,
        })
    }
}

/// Files in memory.
#[derive(Default)]
pub(crate) struct FakeSecretFiles {
    files: Mutex<HashMap<String, String>>,
    writes: Mutex<Vec<String>>,
    refuses_writes: Mutex<bool>,
    refuses_reads: Mutex<bool>,
    lost_share: Mutex<bool>,
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl FakeSecretFiles {
    pub(crate) fn put(&self, path: &str, text: &str) {
        self.files
            .lock()
            .unwrap()
            .insert(path.to_owned(), text.to_owned());
    }

    pub(crate) fn delete(&self, path: &str) {
        self.files.lock().unwrap().remove(path);
    }

    pub(crate) fn text(&self, path: &str) -> Option<String> {
        self.files.lock().unwrap().get(path).cloned()
    }

    /// The source of every write.
    pub(crate) fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    /// Another program has the files open.
    pub(crate) fn refuse_reads(&self) {
        *self.refuses_reads.lock().unwrap() = true;
    }

    /// The network share that holds the files does not answer any more.
    pub(crate) fn lose_share(&self) {
        *self.lost_share.lock().unwrap() = true;
    }

    pub(crate) fn refuse_writes(&self) {
        *self.refuses_writes.lock().unwrap() = true;
    }
}

impl SecretFiles for FakeSecretFiles {
    fn exists(&self, path: &Path) -> bool {
        self.text(&key(path)).is_some()
    }

    fn read(&self, path: &Path) -> std::io::Result<String> {
        if *self.refuses_reads.lock().unwrap() {
            return Err(Error::from(ErrorKind::PermissionDenied));
        }
        if *self.lost_share.lock().unwrap() {
            // ERROR_BAD_NETPATH of Windows
            return Err(Error::from_raw_os_error(53));
        }
        self.text(&key(path))
            .ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn write_json(&self, path: &Path, value: &Value, source: &str) -> bool {
        if *self.refuses_writes.lock().unwrap() {
            return false;
        }
        self.writes.lock().unwrap().push(source.to_owned());
        self.put(&key(path), &value.to_string());
        true
    }

    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        if *self.refuses_writes.lock().unwrap() {
            return Err(Error::from(ErrorKind::PermissionDenied));
        }
        let text = self.read(from)?;
        self.put(&key(to), &text);
        Ok(())
    }

    fn remove(&self, path: &Path) -> std::io::Result<()> {
        if *self.refuses_writes.lock().unwrap() {
            return Err(Error::from(ErrorKind::PermissionDenied));
        }
        self.delete(&key(path));
        Ok(())
    }
}

/// Keeps what was reported, with the name of the failure's class.
#[derive(Default)]
pub(crate) struct RecordedReports(Mutex<Vec<(&'static str, HandledReport)>>);

impl RecordedReports {
    pub(crate) fn taken(&self) -> Vec<(&'static str, HandledReport)> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

impl Reporter for RecordedReports {
    fn report(&self, error: &BoardError, report: HandledReport) {
        self.0.lock().unwrap().push((error.name(), report));
    }
}

impl DefectReports for RecordedReports {
    fn ran_for_bucket(&self, milliseconds: f64) -> String {
        format!("{milliseconds} ms")
    }

    fn output_shape(&self, _output: &str) -> String {
        "the shape".to_owned()
    }

    fn output_length_bucket(&self, output: &str) -> String {
        output.len().to_string()
    }
}

/// The outside of a service with a sign-in of its own.
pub(crate) struct ServiceRig {
    pub(crate) http: Arc<FakeHttp>,
    pub(crate) files: Arc<FakeSecretFiles>,
    pub(crate) store: Arc<FakeSecretStore>,
    vault: Arc<SecretVault>,
    now: i64,
}

impl ServiceRig {
    pub(crate) fn at(now: i64, http: FakeHttp) -> Self {
        let store = Arc::new(FakeSecretStore::with_tag("v11"));
        Self {
            http: Arc::new(http),
            files: Arc::default(),
            vault: Arc::new(SecretVault::new(store.clone())),
            store,
            now,
        }
    }

    pub(crate) fn parts(&self) -> ServiceParts {
        ServiceParts {
            http: self.http.clone(),
            clock: Arc::new(FixedClock(self.now)),
            vault: self.vault.clone(),
            files: self.files.clone(),
            config_folder: "/config".into(),
        }
    }
}

pub(crate) fn to_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

/// The answers of a recording that `fake-fetch.ts` made: each a status, a body and headers.
pub(crate) fn answers_of(recorded: &Value) -> FakeHttp {
    FakeHttp::answering(recorded.as_array().unwrap().iter().map(|answer| {
        let status = answer[0].as_u64().unwrap().try_into().unwrap();
        let headers = answer[2].as_object().into_iter().flatten();
        let headers =
            headers.map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()));
        HttpResponse::whole(
            status,
            headers.collect(),
            answer[1].as_str().unwrap_or_default(),
        )
    }))
}

/// What was asked, as `fake-fetch.ts` writes it.
pub(crate) fn requests_of(http: &FakeHttp) -> Vec<Value> {
    let written = |request: HttpRequest| {
        json!({
            "method": format!("{:?}", request.method).to_uppercase(),
            "url": request.url,
            "headers": request.headers,
            "body": request.body,
        })
    };
    http.requests().into_iter().map(written).collect()
}

/// What a step answered or failed with, as `fake-fetch.ts` writes it.
pub(crate) fn outcome(result: Result<Value, BoardError>) -> Value {
    let error = match result {
        Ok(answer) => return json!({ "answer": answer }),
        Err(error) => error,
    };
    let is_engine_text = matches!(error.name(), "TypeError" | "SyntaxError" | "RangeError");
    let message = if is_engine_text {
        String::new()
    } else {
        error.to_string()
    };
    let mut failure = json!({ "name": error.name(), "message": message });
    if let Some(service) = error.service() {
        failure["status"] = service.status.into();
        if let Some(code) = &service.code {
            failure["code"] = code.as_str().into();
        }
        if let Some(wait) = service.retry_after_ms {
            failure["retryAfterMs"] = to_json(kangentic_shared_types::Number::new(wait));
        }
    }
    json!({ "failure": failure })
}

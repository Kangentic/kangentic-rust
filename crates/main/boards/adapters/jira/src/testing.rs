//! Stand-ins for the outside, for the tests.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Error, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use jiff::tz::TimeZone;
use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::outside::{
    Browser, Clock, CommandOutput, CommandRequest, Commands, DecryptedText, Http, HttpRequest,
    HttpResponse, SecretFiles, SecretStore,
};
use kangentic_boards_shared::shared::adapter::FindImported;
use kangentic_boards_shared::shared::reports::{HandledReport, Reporter};
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_boards_shared::shared::unclassified_defect::DefectReports;
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::service::is_sign_in_refused;

/// A clock that moves only when a test moves it.
pub(crate) struct FixedClock {
    pub(crate) now: AtomicI64,
    pub(crate) zone: TimeZone,
}

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    fn zone(&self) -> TimeZone {
        self.zone.clone()
    }
}

type Answer = Result<HttpResponse, NetworkFailure>;

/// A network with the answers a test gives it, in order.
#[derive(Default)]
pub(crate) struct FakeHttp {
    answers: Mutex<VecDeque<oneshot::Receiver<Answer>>>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl FakeHttp {
    pub(crate) fn with(answers: impl IntoIterator<Item = Answer>) -> Self {
        let http = Self::default();
        for answer in answers {
            assert!(http.answer_later().send(answer).is_ok());
        }
        http
    }

    /// The answer to the next request that has none yet, which waits for it.
    pub(crate) fn answer_later(&self) -> oneshot::Sender<Answer> {
        let (answer, waiting) = oneshot::channel();
        self.answers.lock().unwrap().push_back(waiting);
        answer
    }

    /// How many answers nobody asked for.
    pub(crate) fn unused_answers(&self) -> usize {
        self.answers.lock().unwrap().len()
    }

    /// Answers with a status and a body each. A text is sent as it is, and anything else as JSON.
    pub(crate) fn answering(answers: impl IntoIterator<Item = (u16, Value)>) -> Self {
        Self::with(answers.into_iter().map(|(status, body)| {
            let body = body
                .as_str()
                .map_or_else(|| body.to_string(), str::to_owned);
            Ok(HttpResponse::whole(status, Vec::new(), body))
        }))
    }

    /// The answers of a recording that `fake-fetch.ts` made: each a status, a body and headers.
    pub(crate) fn recorded(recorded: &Value) -> Self {
        Self::with(recorded.as_array().unwrap().iter().map(|answer| {
            let status = answer[0].as_u64().unwrap().try_into().unwrap();
            let headers = answer[2].as_object().into_iter().flatten();
            let headers =
                headers.map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()));
            let body = answer[1].as_str().unwrap_or_default();
            Ok(HttpResponse::whole(status, headers.collect(), body))
        }))
    }

    pub(crate) fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    /// The sign-in of every request.
    pub(crate) fn authorizations(&self) -> Vec<Option<String>> {
        let of = |request: HttpRequest| {
            let mut headers = request.headers.into_iter();
            headers
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| value)
        };
        self.requests().into_iter().map(of).collect()
    }

    /// What was asked, as `fake-fetch.ts` writes it.
    pub(crate) fn written(&self) -> Vec<Value> {
        let written = |request: HttpRequest| {
            json!({
                "method": format!("{:?}", request.method).to_uppercase(),
                "url": request.url,
                "headers": request.headers,
                "body": request.body,
            })
        };
        self.requests().into_iter().map(written).collect()
    }
}

#[async_trait]
impl Http for FakeHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        self.requests.lock().unwrap().push(request);
        let answer = self.answers.lock().unwrap().pop_front();
        // So that a second request at once is asked too, as it is on a real network.
        tokio::task::yield_now().await;
        let answer = answer.expect("the test gave no answer for this request");
        answer.await.expect("the test dropped the answer")
    }
}

/// Programs with the answers a test gives them, in order. The last one is given again and again.
#[derive(Default)]
pub(crate) struct FakeCommands {
    pub(crate) missing: bool,
    pub(crate) answers: Mutex<VecDeque<Result<CommandOutput, BoardError>>>,
    pub(crate) requests: Mutex<Vec<CommandRequest>>,
    pub(crate) searches: Mutex<u32>,
}

#[async_trait]
impl Commands for FakeCommands {
    async fn find(&self, name: &str) -> Option<String> {
        *self.searches.lock().unwrap() += 1;
        // So that two callers at once really overlap.
        tokio::task::yield_now().await;
        (!self.missing).then(|| format!("/usr/bin/{name}"))
    }

    fn environment(&self) -> Vec<(String, String)> {
        vec![("KEPT".to_owned(), "yes".to_owned())]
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

/// A computer without a browser.
pub(crate) struct NoBrowser;

#[async_trait]
impl Browser for NoBrowser {
    async fn open(&self, _url: &str) -> Result<(), BoardError> {
        Err(BoardError::Other("no browser".to_owned()))
    }
}

/// Reports by the name of what failed.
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

/// A secret store that writes the text after a tag.
#[derive(Default)]
pub(crate) struct FakeSecretStore {
    /// Whether it asks for everything it reads to be encrypted again.
    pub(crate) re_encrypts: bool,
    pub(crate) refuses_next: Mutex<bool>,
}

impl FakeSecretStore {
    /// The next text cannot be encrypted.
    pub(crate) fn refuse_next(&self) {
        *self.refuses_next.lock().unwrap() = true;
    }
}

#[async_trait]
impl SecretStore for FakeSecretStore {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        true
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        tokio::task::yield_now().await;
        if std::mem::take(&mut *self.refuses_next.lock().unwrap()) {
            return Err(BoardError::Other("disk full".to_owned()));
        }
        Ok(format!("v11:{text}").into_bytes())
    }

    async fn decrypt(&self, bytes: &[u8]) -> Result<DecryptedText, BoardError> {
        let text = String::from_utf8_lossy(bytes);
        let text = text
            .strip_prefix("v11:")
            .ok_or_else(|| BoardError::Other("invalid ciphertext".to_owned()))?;
        Ok(DecryptedText {
            text: text.to_owned(),
            should_re_encrypt: self.re_encrypts,
        })
    }
}

/// Files in memory.
#[derive(Default)]
pub(crate) struct FakeSecretFiles {
    files: Mutex<HashMap<String, String>>,
    writes: Mutex<Vec<String>>,
    keeps_files: Mutex<bool>,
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

    pub(crate) fn text(&self, path: &str) -> Option<String> {
        self.files.lock().unwrap().get(path).cloned()
    }

    /// The source of every write.
    pub(crate) fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    /// From now on no file can be deleted.
    pub(crate) fn keep_files(&self) {
        *self.keeps_files.lock().unwrap() = true;
    }
}

impl SecretFiles for FakeSecretFiles {
    fn exists(&self, path: &Path) -> bool {
        self.text(&key(path)).is_some()
    }

    fn read(&self, path: &Path) -> std::io::Result<String> {
        self.text(&key(path))
            .ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn write_json(&self, path: &Path, value: &Value, source: &str) -> bool {
        self.writes.lock().unwrap().push(source.to_owned());
        self.put(&key(path), &value.to_string());
        true
    }

    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        let text = self.read(from)?;
        self.put(&key(to), &text);
        Ok(())
    }

    fn remove(&self, path: &Path) -> std::io::Result<()> {
        if *self.keeps_files.lock().unwrap() {
            return Err(Error::from(ErrorKind::PermissionDenied));
        }
        self.files
            .lock()
            .unwrap()
            .remove(&key(path))
            .map(|_| ())
            .ok_or_else(|| Error::from(ErrorKind::NotFound))
    }
}

/// The outside of a service with a sign-in of its own.
pub(crate) struct ServiceRig {
    pub(crate) http: Arc<FakeHttp>,
    pub(crate) files: Arc<FakeSecretFiles>,
    pub(crate) store: Arc<FakeSecretStore>,
    clock: Arc<FixedClock>,
}

impl ServiceRig {
    /// At this moment, as an ISO date.
    pub(crate) fn at(now: &str, http: FakeHttp) -> Self {
        Self::with_store(now, http, FakeSecretStore::default())
    }

    pub(crate) fn with_store(now: &str, http: FakeHttp, store: FakeSecretStore) -> Self {
        Self {
            http: Arc::new(http),
            files: Arc::default(),
            store: Arc::new(store),
            clock: Arc::new(FixedClock {
                now: now
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_millisecond()
                    .into(),
                zone: TimeZone::UTC,
            }),
        }
    }

    /// The same on a computer in this zone.
    pub(crate) fn in_zone(mut self, zone: &str) -> Self {
        self.clock = Arc::new(FixedClock {
            now: self.clock.now_ms().into(),
            zone: TimeZone::get(zone).unwrap(),
        });
        self
    }

    pub(crate) fn wait(&self, milliseconds: i64) {
        self.clock.now.fetch_add(milliseconds, Ordering::SeqCst);
    }

    pub(crate) fn parts(&self) -> ServiceParts {
        ServiceParts {
            http: self.http.clone(),
            clock: self.clock.clone(),
            vault: Arc::new(SecretVault::new(self.store.clone())),
            files: self.files.clone(),
            config_folder: "/config".into(),
        }
    }
}

/// A database that has these already, whatever it is asked.
pub(crate) fn already_imported(ids: HashSet<String>) -> FindImported {
    Arc::new(move |_, _| Ok(ids.clone()))
}

pub(crate) fn to_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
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
    // The original's class for this one has no status.
    if let Some(service) = error.service().filter(|_| !is_sign_in_refused(&error)) {
        failure["status"] = service.status.into();
        if let Some(code) = &service.code {
            failure["code"] = code.as_str().into();
        }
        if let Some(wait) = service.retry_after_ms {
            failure["retryAfterMs"] = to_json(Number::new(wait));
        }
    }
    json!({ "failure": failure })
}

/// A browser that keeps what it was asked to open.
#[derive(Default)]
pub(crate) struct KeptBrowser(Mutex<Vec<String>>);

impl KeptBrowser {
    pub(crate) fn opened(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

#[async_trait]
impl Browser for KeptBrowser {
    async fn open(&self, url: &str) -> Result<(), BoardError> {
        self.0.lock().unwrap().push(url.to_owned());
        Ok(())
    }
}

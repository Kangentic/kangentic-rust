//! What a person types into a connect form of a board, up to the request that leaves. The network only answers here
//! which service two of the servers run.

use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_boards_asana::{AsanaClient, AsanaConnection};
use kangentic_boards_bitbucket::{BitbucketConnection, bitbucket_accounts};
use kangentic_boards_gitlab::{GitLabConnection, gitlab_accounts};
use kangentic_boards_jira::{JiraAccounts, JiraConnection};
use kangentic_boards_linear::{LinearClient, LinearConnection};
use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::outside::{
    Browser, DecryptedText, Http, HttpRequest, HttpResponse, SecretFiles, SecretStore, SystemClock,
};
use kangentic_boards_shared::shared::loopback_sign_in::LoopbackSignIns;
use kangentic_boards_shared::shared::secrets::SecretVault;
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_boards_trello::{TrelloClient, TrelloConnection};
use kangentic_pr::report::PrReporter;
use kangentic_shared_types::ipc;
use serde_json::{Value, json};
use tokio::sync::Notify;

use super::told;
use crate::register_all::messages::{self, BoardConnections};
use crate::tests::ask::One;

/// Every request and every page opened, as one line of text each.
#[derive(Clone, Default)]
struct Sent {
    lines: Arc<Mutex<Vec<String>>>,
    /// Says that the browser opened a page.
    opened: Arc<Notify>,
}

impl Sent {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.lock().unwrap())
    }
}

#[async_trait]
impl Http for Sent {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        let line = format!(
            "{} {:?} {}",
            request.url,
            request.headers,
            request.body.as_deref().unwrap_or_default()
        );
        self.lines.lock().unwrap().push(line);
        // Before a token goes to a server of the user's own, the server has to say what it runs.
        let (status, says) = match request.url.as_str() {
            "https://lab.example.org/api/v4/version" => {
                (401, json!({ "message": "401 Unauthorized" }))
            }
            "https://bucket.example.org/rest/api/1.0/application-properties" => (
                200,
                json!({ "displayName": "Bitbucket", "version": "8.19.4" }),
            ),
            _ => return Err(NetworkFailure::Failed { code: None }),
        };
        Ok(HttpResponse::whole(status, Vec::new(), says.to_string()))
    }
}

#[async_trait]
impl Browser for Sent {
    async fn open(&self, url: &str) -> Result<(), BoardError> {
        self.lines.lock().unwrap().push(url.to_owned());
        self.opened.notify_one();
        Ok(())
    }
}

/// A computer with nothing saved.
struct NothingSaved;

/// A computer that has every sign-in file. It notes which one goes.
struct SavedFiles(Sent);

impl SecretFiles for SavedFiles {
    fn exists(&self, _: &Path) -> bool {
        true
    }

    fn read(&self, _: &Path) -> io::Result<String> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    }

    fn write_json(&self, _: &Path, _: &Value, _: &str) -> bool {
        false
    }

    fn copy(&self, _: &Path, _: &Path) -> io::Result<()> {
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let name = path.file_name().unwrap().to_string_lossy();
        let line = format!("remove {name}");
        self.0.lines.lock().unwrap().push(line);
        Ok(())
    }
}

impl SecretFiles for NothingSaved {
    fn exists(&self, _: &Path) -> bool {
        false
    }

    fn read(&self, _: &Path) -> io::Result<String> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }

    fn write_json(&self, _: &Path, _: &Value, _: &str) -> bool {
        false
    }

    fn copy(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::NotFound))
    }

    fn remove(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl SecretStore for NothingSaved {
    fn is_ready(&self) -> bool {
        true
    }

    async fn is_available(&self) -> bool {
        true
    }

    async fn encrypt(&self, text: &str) -> Result<Vec<u8>, BoardError> {
        Ok(text.as_bytes().to_vec())
    }

    async fn decrypt(&self, _: &[u8]) -> Result<DecryptedText, BoardError> {
        Err(BoardError::Other("nothing was saved".to_owned()))
    }
}

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        false
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

fn connections(sent: &Sent) -> Rc<BoardConnections> {
    connections_over(sent, Arc::new(NothingSaved))
}

fn connections_over(sent: &Sent, files: Arc<dyn SecretFiles>) -> Rc<BoardConnections> {
    let services = ServiceParts {
        http: Arc::new(sent.clone()),
        clock: Arc::new(SystemClock),
        vault: Arc::new(SecretVault::new(Arc::new(NothingSaved))),
        files,
        config_folder: "/config".into(),
    };
    let (sign_ins, browser) = (LoopbackSignIns::default(), Arc::new(sent.clone()));
    let asana = AsanaClient::new(&services);
    let linear = Arc::new(LinearClient::new(&services));
    let trello = Arc::new(TrelloClient::new(&services));
    Rc::new(BoardConnections {
        asana: AsanaConnection::new(&asana),
        jira: JiraConnection::new(
            JiraAccounts::new(&services),
            sign_ins.clone(),
            browser.clone(),
        ),
        linear: LinearConnection::new(linear, sign_ins.clone(), browser.clone()),
        trello: TrelloConnection::new(trello, sign_ins.clone(), browser.clone()),
        gitlab: GitLabConnection::new(
            gitlab_accounts(&services),
            sign_ins.clone(),
            browser.clone(),
            Arc::new(PrReporter::new(Arc::new(NoReports))),
        ),
        bitbucket: BitbucketConnection::new(bitbucket_accounts(&services), sign_ins, browser),
    })
}

#[tokio::test]
async fn what_is_typed_into_a_connect_form_reaches_that_service() {
    let sent = Sent::default();
    let connections = connections(&sent);
    let key = "not-a-real-trello-key";
    // The message, what the page sends, and what has to leave: the server, then what was typed.
    let cases = [
        (
            ipc::BOARDS_ASANA_SET_PAT,
            json!({ "input": { "token": "typed-asana-word-not-a-real-one-000000000000" } }),
            "app.asana.com",
            "typed-asana-word",
        ),
        (
            ipc::BOARDS_LINEAR_SET_API_KEY,
            json!({ "input": { "apiKey": "typed-linear-word" } }),
            "api.linear.app",
            "typed-linear-word",
        ),
        (
            ipc::BOARDS_TRELLO_CONNECT,
            json!({ "input": { "kind": "own-key", "apiKey": key, "token": "typedToken" } }),
            "api.trello.com",
            "typedToken",
        ),
        (
            ipc::BOARDS_TRELLO_OPEN_APPROVAL,
            json!({ "input": { "kind": "own-key", "apiKey": key } }),
            "trello.com",
            key,
        ),
        (
            ipc::BOARDS_JIRA_DETECT_SITE,
            json!({ "siteOrUrl": "jira.example.com" }),
            "https://",
            "jira.example.com",
        ),
        (
            ipc::BOARDS_JIRA_CONNECT,
            json!({ "input": {
                "site": "jira.example.org", "method": "pat", "secret": "typed-jira-word",
            } }),
            "https://jira.example.org/",
            "Bearer typed-jira-word",
        ),
        (
            ipc::BOARDS_GITLAB_DETECT_SERVER,
            json!({ "siteOrUrl": "lab.example.com" }),
            "https://",
            "lab.example.com",
        ),
        (
            ipc::BOARDS_GITLAB_CONNECT_TOKEN,
            json!({ "input": { "site": "lab.example.org", "token": "typed-gitlab-word" } }),
            "https://lab.example.org/",
            "Bearer typed-gitlab-word",
        ),
        (
            ipc::BOARDS_BITBUCKET_DETECT_SERVER,
            json!({ "siteOrUrl": "bucket.example.com" }),
            "https://",
            "bucket.example.com",
        ),
        (
            ipc::BOARDS_BITBUCKET_CONNECT_TOKEN,
            json!({ "input": { "site": "bucket.example.org", "token": "typed-bucket-word" } }),
            "https://bucket.example.org/",
            "Bearer typed-bucket-word",
        ),
    ];
    for (name, params, server, typed) in cases {
        // The answer says that the service was not reached, in its own way. What left is what counts.
        let register = |to: &mut One| messages::board_connections(to, &connections);
        drop(told(register, name, params).await);
        let lines = sent.take();
        assert!(
            lines
                .iter()
                .any(|line| line.contains(server) && line.contains(typed)),
            "{name}: {lines:?}"
        );
    }
}

#[tokio::test]
async fn no_service_is_connected_on_a_computer_with_nothing_saved() {
    let sent = Sent::default();
    let connections = connections(&sent);
    let cases = [
        (ipc::BOARDS_ASANA_AUTH_STATUS, json!({})),
        (ipc::BOARDS_JIRA_AUTH_STATUS, json!({ "target": null })),
        (ipc::BOARDS_LINEAR_AUTH_STATUS, json!({})),
        (ipc::BOARDS_TRELLO_AUTH_STATUS, json!({})),
        (ipc::BOARDS_GITLAB_AUTH_STATUS, json!({ "target": null })),
        (ipc::BOARDS_BITBUCKET_AUTH_STATUS, json!({ "target": null })),
    ];
    for (name, params) in cases {
        let register = |to: &mut One| messages::board_connections(to, &connections);
        let answer = told(register, name, params).await.unwrap();
        assert_eq!(answer["connected"], json!(false), "{name}");
    }
    assert_eq!(sent.take(), Vec::<String>::new());
}

/// The status is about the link that was pasted, not about sign-ins in general.
#[tokio::test]
async fn a_status_is_asked_for_the_server_of_the_pasted_link() {
    let sent = Sent::default();
    let connections = connections(&sent);
    let register = |to: &mut One| messages::board_connections(to, &connections);
    let params = json!({ "target": "https://lab.example.net/group/project" });
    // The server does not answer, so this may say that it failed.
    drop(told(register, ipc::BOARDS_GITLAB_AUTH_STATUS, params).await);
    let lines = sent.take();
    assert!(
        lines.iter().any(|line| line.contains("lab.example.net")),
        "{lines:?}"
    );

    let register = |to: &mut One| messages::board_connections(to, &connections);
    let params = json!({ "target": "https://bitbucket.org/some-workspace/some-repo" });
    let answer = told(register, ipc::BOARDS_BITBUCKET_AUTH_STATUS, params)
        .await
        .unwrap();
    assert_eq!(answer["site"], json!("https://bitbucket.org"));
}

#[tokio::test]
async fn disconnecting_deletes_the_saved_sign_in_of_that_service_alone() {
    let cases = [
        (
            ipc::BOARDS_ASANA_CLEAR_CREDENTIAL,
            "remove asana-credentials.json",
        ),
        (
            ipc::BOARDS_TRELLO_CLEAR_CREDENTIAL,
            "remove trello-credentials.json",
        ),
    ];
    for (name, gone) in cases {
        let sent = Sent::default();
        let connections = connections_over(&sent, Arc::new(SavedFiles(sent.clone())));
        let register = |to: &mut One| messages::board_connections(to, &connections);
        told(register, name, json!({})).await.unwrap();
        assert_eq!(sent.take(), [gone], "{name}");
    }
}

/// The sign-in waits on a port of this computer alone. The browser here only notes the page.
#[tokio::test]
async fn a_browser_sign_in_opens_its_page_again_and_can_be_cancelled() {
    let cases = [
        (
            [
                ipc::BOARDS_TRELLO_SIGN_IN,
                ipc::BOARDS_TRELLO_REOPEN_SIGN_IN,
                ipc::BOARDS_TRELLO_CANCEL_SIGN_IN,
            ],
            "trello.com",
            json!({ "ok": false, "cancelled": true }),
        ),
        (
            [
                ipc::BOARDS_BITBUCKET_SIGN_IN,
                ipc::BOARDS_BITBUCKET_REOPEN_SIGN_IN,
                ipc::BOARDS_BITBUCKET_CANCEL_SIGN_IN,
            ],
            "bitbucket.org",
            json!({ "ok": false, "code": "cancelled" }),
        ),
    ];
    for ([sign_in, reopen, cancel], server, cancelled) in cases {
        let sent = Sent::default();
        let connections = connections(&sent);
        let ask = |name| {
            let register = |to: &mut One| messages::board_connections(to, &connections);
            told(register, name, json!({}))
        };
        let mut waiting = Box::pin(ask(sign_in));
        tokio::select! {
            answer = &mut waiting => panic!("{sign_in} did not wait: {answer:?}"),
            () = sent.opened.notified() => {}
        }
        ask(reopen).await.unwrap();
        let lines = sent.take();
        assert_eq!(lines.len(), 2, "{reopen}: {lines:?}");
        assert!(lines.iter().all(|line| line.contains(server)), "{lines:?}");
        ask(cancel).await.unwrap();
        assert_eq!(waiting.await.unwrap(), cancelled, "{sign_in}");
    }
}

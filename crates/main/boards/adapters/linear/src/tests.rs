//! Compares every request to Linear, and what comes of it, with the original. What the original does with a
//! saved sign-in is from its own tests, because its files are Electron's.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{IssueTracker, LinearSetApiKeyInput, Secret};
use serde_json::{Value, json};

use super::client::LinearClient;
use super::oauth::{build_authorize_url, sign_in_options};
use super::tokens::{
    AuthorizationCode, LinearViewer, exchange_authorization_code, refresh_access_token,
    revoke_token,
};
use super::*;
use crate::error::NetworkFailure;
use crate::js_date::parse_date;
use crate::outside::{Clock, Http, HttpRequest, HttpResponse};
use crate::shared::adapter::{BoardAdapter, FindImported};
use crate::shared::loopback_sign_in::{
    CallbackQuery, LoopbackAnswer, LoopbackSignInResult, LoopbackSignIns,
};
use crate::testing::{
    FakeBrowser, FakeHttp, ServiceRig, answers_of, outcome, requests_of, to_json,
};
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};

const NOW: &str = "2026-11-17T12:00:00.000Z";
const FILE: &str = "/config/linear-credentials.json";

struct Rig {
    outside: ServiceRig,
    linear: Arc<LinearClient>,
}

impl Rig {
    async fn new(signed_in: Option<&LinearCredential>, http: FakeHttp) -> Self {
        let outside = ServiceRig::at(parse_date(NOW, &jiff::tz::TimeZone::UTC).unwrap(), http);
        let linear = Arc::new(LinearClient::new(&outside.parts()));
        if let Some(credential) = signed_in {
            linear.account.save(credential).await.unwrap();
        }
        Self { outside, linear }
    }

    async fn answering(signed_in: &LinearCredential, answers: Vec<(u16, Value)>) -> Self {
        let answers = answers
            .into_iter()
            .map(|(status, body)| HttpResponse::whole(status, Vec::new(), body.to_string()));
        Self::new(Some(signed_in), FakeHttp::answering(answers)).await
    }

    /// The sign-in of every request to the API.
    fn authorizations(&self) -> Vec<String> {
        let requests = self.outside.http.requests();
        let sent = requests.iter().flat_map(|request| &request.headers);
        sent.filter(|(name, _)| name == "Authorization")
            .map(|(_, value)| value.clone())
            .collect()
    }

    fn token_requests(&self) -> Vec<String> {
        let requests = self.outside.http.requests();
        let to_tokens = requests
            .into_iter()
            .filter(|request| request.url.contains("/oauth/"));
        to_tokens.filter_map(|request| request.body).collect()
    }
}

fn credential(sign_in: LinearSignIn, saved_at: &str) -> LinearCredential {
    LinearCredential {
        user_name: "dana".to_owned(),
        organization_url_key: "acme".to_owned(),
        saved_at: saved_at.to_owned(),
        sign_in,
    }
}

fn api_key(key: &str) -> LinearCredential {
    let api_key = Secret(key.to_owned());
    credential(LinearSignIn::ApiKey { api_key }, NOW)
}

fn browser(name: &str, expires_at: &str, saved_at: &str) -> LinearCredential {
    let tokens = LinearTokens {
        access_token: Secret(format!("access-{name}")),
        refresh_token: Secret(format!("refresh-{name}")),
        expires_at: expires_at.to_owned(),
    };
    credential(LinearSignIn::Oauth(tokens), saved_at)
}

const TOMORROW: &str = "2026-11-18T12:00:00.000Z";
const IN_A_MINUTE: &str = "2026-11-17T12:01:00.000Z";

fn viewer() -> (u16, Value) {
    let viewer =
        json!({ "name": "Dana Park", "displayName": "dana", "organization": { "urlKey": "acme" } });
    (200, json!({ "data": { "viewer": viewer } }))
}

fn unauthenticated() -> (u16, Value) {
    let error = json!({ "message": "Authentication required", "extensions": { "code": "AUTHENTICATION_ERROR" } });
    (401, json!({ "errors": [error] }))
}

fn new_tokens() -> (u16, Value) {
    (
        200,
        json!({ "access_token": "access-new", "refresh_token": "refresh-new", "expires_in": 86_400 }),
    )
}

async fn step(rig: &Rig, adapter: &LinearAdapter, step: &Value) -> Result<Value, BoardError> {
    let linear = &rig.linear;
    let (http, clock) = (&*rig.outside.http, &*linear.account.clock);
    let given = &step[1];
    let text = || given.as_str().unwrap().to_owned();
    let who = |viewer: Option<Value>| {
        LinearViewer::read(viewer.as_ref()).map(|viewer| {
            json!({
                "userName": viewer.user_name,
                "organizationUrlKey": viewer.organization_url_key,
                "savedAt": NOW,
            })
        })
    };
    Ok(match step[0].as_str().unwrap() {
        "fetch" => {
            let imported: HashSet<String> = serde_json::from_value(step[2].clone()).unwrap();
            let find: FindImported = Arc::new(move |_, _| Ok(imported.clone()));
            let input = serde_json::from_value(given.clone()).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "check" => to_json(adapter.check_cli(None, None).await?),
        "label" => to_json(adapter.resolve_label(&text()).unwrap().await?),
        "issue" => {
            let repository = given.get("repository").cloned().unwrap_or(json!("aCME"));
            let is_github = given["tracker"] == "github";
            let link = ParsedIssueLink {
                tracker: if is_github {
                    IssueTracker::Github
                } else {
                    IssueTracker::Linear
                },
                issue_id: "ENG-7".to_owned(),
                display_id: "ENG-7".to_owned(),
                repository: repository.as_str().map(str::to_owned),
                url: "https://linear.app/acme/issue/ENG-7".to_owned(),
                pull_request: false,
            };
            to_json(adapter.get_issue(&link).unwrap().await?)
        }
        "teams" => {
            let teams = linear.list_teams().await?;
            teams
                .iter()
                .map(|team| json!({ "id": team.id, "key": team.key, "name": team.name }))
                .collect()
        }
        "validate-key" => who(linear.account.validate(&api_key(&text()).sign_in).await?)?,
        "validate-token" => {
            let LinearSignIn::Oauth(mut tokens) = browser("x", TOMORROW, NOW).sign_in else {
                panic!()
            };
            tokens.access_token = Secret(text());
            who(linear
                .account
                .validate(&LinearSignIn::Oauth(tokens))
                .await?)?
        }
        "exchange" => {
            let code = AuthorizationCode {
                code: given["code"].as_str().unwrap(),
                code_verifier: given["codeVerifier"].as_str().unwrap(),
                redirect_uri: given["redirectUri"].as_str().unwrap(),
            };
            to_json(exchange_authorization_code(http, code, clock).await?)
        }
        "refresh" => to_json(refresh_access_token(http, &Secret(text()), clock).await?),
        "revoke" => to_json(revoke_token(http, &Secret(text())).await?),
        method => panic!("{method}"),
    })
}

async fn replay(case: &Case) -> Value {
    let signed_in = credential::parse(&case.raw_argument(0).unwrap().to_string())
        .unwrap()
        .unwrap();
    let rig = Rig::new(Some(&signed_in), answers_of(case.raw_argument(2).unwrap())).await;
    let adapter = LinearAdapter::new(rig.linear.clone());
    let mut outcomes = Vec::new();
    for given in case.raw_argument(1).unwrap().as_array().unwrap() {
        outcomes.push(outcome(step(&rig, &adapter, given).await));
    }
    json!({ "requests": requests_of(&rig.outside.http), "steps": outcomes })
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "linear-requests") {
        case.assert_returns(&replay(&case).await);
    }
}

#[test]
fn reads_saved_sign_ins_and_links_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "linear-credential") {
        let credential = credential::parse(&case.argument::<String>(0)).unwrap();
        let saved = credential.map(|credential| serde_json::to_string(&credential).unwrap());
        case.assert_returns(&json!({ "saved": saved }));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "linear-url") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        case.assert_result(&parsed.map(|team| (URL_PARSER.build_label)(&team)));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "linear-authorize-url") {
        let [redirect_uri, challenge, state]: [String; 3] =
            [0, 1, 2].map(|index| case.argument(index));
        case.assert_returns(&build_authorize_url(&redirect_uri, &challenge, &state).unwrap());
    }
}

#[test]
fn keeps_every_secret_out_of_a_log() {
    let shown = format!(
        "{:?} {:?}",
        api_key("lin_api_x"),
        browser("x", TOMORROW, NOW)
    );
    assert!(
        !shown.contains("lin_api_x") && !shown.contains("access-x") && !shown.contains("refresh-x")
    );
}

/// A network that takes a minute for each answer, and the clock that shows it.
struct SlowNetwork(AtomicI64);

#[async_trait::async_trait]
impl Http for SlowNetwork {
    async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, NetworkFailure> {
        self.0.fetch_add(60_000, Ordering::SeqCst);
        let (status, tokens) = new_tokens();
        Ok(HttpResponse::whole(status, Vec::new(), tokens.to_string()))
    }
}

impl Clock for SlowNetwork {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    fn zone(&self) -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::UTC
    }
}

#[tokio::test]
async fn a_token_lives_from_the_moment_it_arrives() {
    let slow = SlowNetwork(AtomicI64::new(0));
    let tokens = refresh_access_token(&slow, &Secret("r".to_owned()), &slow).await;
    assert_eq!(tokens.unwrap().expires_at, "1970-01-02T00:01:00.000Z");
}

/// Node 24's own texts. A recording leaves out the text of a `TypeError`.
#[test]
fn says_what_is_missing_of_who_signed_in() {
    let nobody = json!({ "organization": null });
    for (viewer, error) in [
        (None, "undefined (reading 'displayName')"),
        (Some(&Value::Null), "null (reading 'displayName')"),
        (Some(&json!({})), "undefined (reading 'urlKey')"),
        (Some(&nobody), "null (reading 'urlKey')"),
    ] {
        let missing = LinearViewer::read(viewer).unwrap_err();
        assert_eq!(missing.name(), "TypeError");
        assert_eq!(
            missing.to_string(),
            format!("Cannot read properties of {error}")
        );
    }
}

/// The rest is from `linear-client.test.ts`.
#[tokio::test]
async fn forgets_a_refused_key() {
    let rig = Rig::answering(&api_key("lin_api_test"), vec![unauthenticated()]).await;
    let error = rig.linear.check_viewer().await.unwrap_err();
    assert_eq!(error.to_string(), "Authentication required");
    assert_eq!(rig.outside.files.text(FILE), None);
    let error = rig.linear.check_viewer().await.unwrap_err();
    assert_eq!(error, BoardError::refusal("Not connected to Linear."));
}

#[tokio::test]
async fn renews_a_refused_sign_in_once_and_asks_again() {
    let answers = vec![unauthenticated(), new_tokens(), viewer()];
    let rig = Rig::answering(&browser("old", TOMORROW, NOW), answers).await;
    rig.linear.check_viewer().await.unwrap();
    assert_eq!(
        rig.authorizations(),
        ["Bearer access-old", "Bearer access-new"]
    );
    assert!(rig.token_requests()[0].contains("refresh_token=refresh-old"));
    assert_eq!(
        rig.linear.credential().await,
        Some(browser("new", TOMORROW, NOW))
    );
}

#[tokio::test]
async fn signs_out_when_the_renewed_sign_in_is_refused_too() {
    let answers = vec![unauthenticated(), new_tokens(), unauthenticated()];
    let rig = Rig::answering(&browser("old", TOMORROW, NOW), answers).await;
    assert!(rig.linear.check_viewer().await.is_err());
    assert_eq!(rig.linear.credential().await, None);
}

#[tokio::test(start_paused = true)]
async fn signs_out_only_when_the_renewal_is_refused() {
    let expiring = browser("old", IN_A_MINUTE, NOW);
    for (status, requests, is_signed_in) in [
        (400, 1, false),
        (401, 1, false),
        (408, 1, true),
        (503, 3, true),
    ] {
        let refusal = (status, json!({ "error_description": "Linear says no" }));
        let rig = Rig::answering(&expiring, vec![refusal; requests]).await;
        let error = rig.linear.check_viewer().await.unwrap_err();
        assert_eq!(error.to_string(), "Linear says no");
        assert_eq!(rig.token_requests().len(), requests);
        assert_eq!(
            rig.linear.credential().await.is_some(),
            is_signed_in,
            "{status}"
        );
    }
}

#[tokio::test]
async fn callers_at_once_share_one_renewal() {
    for expires_at in [IN_A_MINUTE, "not-a-date"] {
        let answers = vec![new_tokens(), viewer(), viewer()];
        let rig = Rig::answering(&browser("old", expires_at, NOW), answers).await;
        let both = tokio::join!(rig.linear.check_viewer(), rig.linear.check_viewer());
        assert_eq!(both, (Ok(()), Ok(())));
        assert_eq!(rig.token_requests().len(), 1);
        assert_eq!(
            rig.authorizations(),
            ["Bearer access-new", "Bearer access-new"]
        );
    }
}

#[tokio::test]
async fn a_renewal_reaches_the_disk_when_its_caller_leaves() {
    let old = browser("old", IN_A_MINUTE, NOW);
    let rig = Rig::answering(&old, vec![new_tokens()]).await;
    {
        let mut asking = Box::pin(rig.linear.check_viewer());
        while rig.token_requests().is_empty() {
            tokio::select! {
                biased;
                _ = &mut asking => panic!("it cannot be done yet"),
                () = tokio::task::yield_now() => {}
            }
        }
    }
    while rig.linear.credential().await.as_ref() == Some(&old) {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        rig.linear.credential().await,
        Some(browser("new", TOMORROW, NOW))
    );
}

#[tokio::test]
async fn a_sign_in_saved_meanwhile_is_used_and_never_deleted() {
    let old = browser("old", IN_A_MINUTE, NOW);
    let LinearSignIn::Oauth(tokens) = &old.sign_in else {
        panic!()
    };
    let newer = api_key("lin_api_new");
    let rig = Rig::answering(&newer, Vec::new()).await;
    let used = rig.linear.account.renew_or_disconnect(&old, tokens).await;
    assert_eq!(used, Ok(newer.clone()));
    rig.linear.account.disconnect(&old).await;
    rig.linear.account.disconnect(&api_key("lin_api_old")).await;
    assert_eq!(rig.linear.credential().await, Some(newer));
}

#[tokio::test]
async fn keeps_linears_error_when_the_file_cannot_be_deleted() {
    let rig = Rig::answering(&api_key("lin_api_test"), vec![unauthenticated()]).await;
    rig.outside.files.refuse_writes();
    let log = kangentic_port_fixtures::Log::listen();
    let error = rig.linear.check_viewer().await.unwrap_err();
    assert_eq!(error.to_string(), "Authentication required");
    assert!(rig.outside.files.text(FILE).is_some());
    let named = ["WARN", "could not clear the refused credential", "error="];
    log.assert_says(&named, &["lin_api_test"]);
}

#[tokio::test]
async fn renews_a_sign_in_that_is_a_week_old() {
    let old = "2026-11-08T12:00:00.000Z";
    let recent = "2026-11-11T12:00:00.000Z";
    let key = credential(api_key("k").sign_in, old);
    for (signed_in, is_renewed) in [
        (browser("old", TOMORROW, old), true),
        (browser("old", TOMORROW, ""), true),
        (browser("old", TOMORROW, recent), false),
        (key, false),
    ] {
        let rig = Rig::answering(&signed_in, vec![new_tokens()]).await;
        let adapter = LinearAdapter::new(rig.linear.clone());
        adapter.keep_sign_in_alive(None).unwrap().await.unwrap();
        assert_eq!(rig.outside.http.requests().len(), usize::from(is_renewed));
        assert_eq!(rig.linear.credential().await != Some(signed_in), is_renewed);
    }
    for (status, is_failure) in [(401, false), (503, true)] {
        let refusal = (status, json!({ "error": "no" }));
        let rig = Rig::answering(&browser("old", TOMORROW, old), vec![refusal]).await;
        assert_eq!(
            rig.linear.keep_sign_in_alive(0).await,
            Ok(()),
            "it is not due in 1970"
        );
        let now = rig.linear.account.clock.now_ms();
        assert_eq!(
            rig.linear.keep_sign_in_alive(now).await.is_err(),
            is_failure
        );
        assert_eq!(rig.linear.credential().await.is_some(), is_failure);
    }
}

#[tokio::test]
async fn keeps_the_cursors_of_the_16_newest_walks() {
    let pages = (0..20).map(|number| {
        let page = json!({ "nodes": [], "pageInfo": { "hasNextPage": true, "endCursor": format!("cursor-{number}") } });
        (200, json!({ "data": { "issues": page } }))
    });
    let rig = Rig::answering(&api_key("k"), pages.collect()).await;
    let list = async |page: f64, day: u32| {
        let since = format!("2026-11-{day:02}T00:00:00.000Z");
        let size = kangentic_shared_types::Number::new(50.0);
        let page = kangentic_shared_types::Number::new(page);
        rig.linear
            .list_issues("ENG", page, size, Some(&since))
            .await
    };
    for day in 1..=17 {
        list(1.0, day).await.unwrap();
    }
    assert!(list(2.0, 1).await.unwrap_err().is_refusal());
    for (day, cursor) in [(2, "cursor-1"), (17, "cursor-16")] {
        list(2.0, day).await.unwrap();
        let requests = rig.outside.http.requests();
        let body = requests.last().unwrap().body.as_ref().unwrap();
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["variables"]["after"], cursor);
    }
}

#[tokio::test]
async fn shows_the_sign_in_only_to_linears_own_files() {
    let image = || Ok(HttpResponse::whole(200, Vec::new(), "bytes"));
    let http = FakeHttp::with([image(), image(), image(), image()]);
    let rig = Rig::new(Some(&api_key("lin_api_test")), http).await;
    let text = "![a](https://uploads.linear.app/x/a.png) ![bad](https://) ![b](https://example.com/b.pdf) \
                ![c](https://uploads.linear.app:8443/c.png) ![d](http://uploads.linear.app/d.png)";
    let adapter = LinearAdapter::new(rig.linear.clone());
    let downloads = adapter.download_images(text).await.unwrap();
    let kinds: Vec<_> = downloads
        .attachments
        .iter()
        .map(|file| file.media_type.as_str())
        .collect();
    assert_eq!(
        (kinds, downloads.skipped_count),
        (
            vec!["image/png", "application/pdf", "image/png", "image/png"],
            1
        )
    );
    assert_eq!(rig.authorizations(), ["lin_api_test"]);
    assert_eq!(rig.outside.http.requests()[0].headers.len(), 1);
    rig.outside.files.delete(FILE);
    assert!(
        adapter
            .download_images(text)
            .await
            .unwrap_err()
            .is_refusal()
    );
}

#[tokio::test]
async fn is_not_connected_without_a_saved_sign_in() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    let adapter = LinearAdapter::new(rig.linear.clone());
    let checked = adapter.check_cli(None, None).await.unwrap();
    assert_eq!(
        to_json(checked),
        json!({ "available": true, "authenticated": false, "error": "Not connected to Linear." })
    );
    let status = connection(&rig, FakeBrowser::default()).auth_status().await;
    assert_eq!(
        to_json(status),
        json!({ "connected": false, "signInAvailable": true })
    );
}

#[tokio::test]
async fn a_lookup_with_no_connection_is_unavailable() {
    let failure = NetworkFailure::Failed {
        code: Some("ENOTFOUND".to_owned()),
    };
    let rig = Rig::new(Some(&api_key("k")), FakeHttp::with([Err(failure)])).await;
    let link = ParsedIssueLink {
        tracker: IssueTracker::Linear,
        issue_id: "ENG-7".to_owned(),
        display_id: "ENG-7".to_owned(),
        repository: Some("acme".to_owned()),
        url: String::new(),
        pull_request: false,
    };
    let adapter = LinearAdapter::new(rig.linear.clone());
    assert_eq!(
        adapter.get_issue(&link).unwrap().await,
        Ok(IssueLookupResult::Unavailable)
    );
}

fn connection(rig: &Rig, browser: FakeBrowser) -> LinearConnection {
    LinearConnection::new(
        rig.linear.clone(),
        LoopbackSignIns::default(),
        Arc::new(browser),
    )
}

/// From `linear-ipc-handlers.test.ts`.
#[tokio::test]
async fn saves_a_key_only_when_linear_knows_it() {
    let input = |key: &str| LinearSetApiKeyInput {
        api_key: Secret(key.to_owned()),
    };
    let rig = Rig::new(None, FakeHttp::default()).await;
    let spaces = "An API key has no spaces. Copy it again from Linear.";
    for (key, error) in [
        ("", "Paste your API key."),
        ("  ", "Paste your API key."),
        ("lin_api abc", spaces),
    ] {
        let answer = connection(&rig, FakeBrowser::default())
            .set_api_key(&input(key))
            .await;
        assert_eq!(
            to_json(answer.unwrap()),
            json!({ "ok": false, "error": error })
        );
    }
    let rig = Rig::answering(
        &api_key("before"),
        vec![unauthenticated(), viewer(), (200, json!({ "data": null }))],
    )
    .await;
    let connection = connection(&rig, FakeBrowser::default());
    let refused = connection.set_api_key(&input("lin_api_bad")).await.unwrap();
    assert_eq!(
        to_json(refused),
        json!({ "ok": false, "error": "Authentication required" })
    );
    assert_eq!(rig.linear.credential().await, Some(api_key("before")));
    let saved = connection
        .set_api_key(&input("  lin_api_good  "))
        .await
        .unwrap();
    assert_eq!(to_json(saved), json!({ "ok": true }));
    assert_eq!(rig.linear.credential().await, Some(api_key("lin_api_good")));
    let status = to_json(connection.auth_status().await);
    assert_eq!(
        status,
        json!({ "connected": true, "kind": "api_key", "userName": "dana", "signInAvailable": true })
    );
    let defect = connection
        .set_api_key(&input("lin_api_good"))
        .await
        .unwrap_err();
    assert_eq!(defect.name(), "TypeError");
}

#[tokio::test]
async fn saves_a_browser_sign_in_or_takes_it_back() {
    let LinearSignIn::Oauth(tokens) = browser("new", TOMORROW, NOW).sign_in else {
        panic!()
    };
    let done = || Ok(LoopbackSignInResult::Done(tokens.clone()));
    let rig = Rig::answering(&api_key("before"), vec![viewer()]).await;
    let saved = connection(&rig, FakeBrowser::default())
        .finish(done())
        .await
        .unwrap();
    assert_eq!(to_json(saved), json!({ "ok": true }));
    assert_eq!(
        rig.linear.credential().await,
        Some(browser("new", TOMORROW, NOW))
    );

    let log = kangentic_port_fixtures::Log::listen();
    for revoked in [200, 500] {
        let answers = vec![unauthenticated(), (revoked, json!({}))];
        let rig = Rig::answering(&api_key("before"), answers).await;
        let refused = connection(&rig, FakeBrowser::default())
            .finish(done())
            .await
            .unwrap();
        assert_eq!(
            to_json(refused),
            json!({ "ok": false, "error": "Authentication required" })
        );
        assert_eq!(rig.token_requests(), ["token=refresh-new"]);
        assert_eq!(rig.linear.credential().await, Some(api_key("before")));
    }
    let named = ["WARN", "revoke after a failed sign-in failed", "error="];
    log.assert_says(&named, &["refresh-new", "access-new"]);

    // Only a check that fails takes the sign-in back. One that belongs to nobody fails after it.
    for (data, is_revoked) in [
        (json!(null), true),
        (json!({}), false),
        (json!({ "viewer": null }), false),
        (json!({ "viewer": {} }), false),
    ] {
        let answers = vec![(200, json!({ "data": data })), (200, json!({}))];
        let rig = Rig::answering(&api_key("before"), answers).await;
        let connection = connection(&rig, FakeBrowser::default());
        let defect = connection.finish(done()).await.unwrap_err();
        assert_eq!(defect.name(), "TypeError");
        assert_eq!(
            rig.token_requests().len(),
            usize::from(is_revoked),
            "{data}"
        );
        assert_eq!(rig.linear.credential().await, Some(api_key("before")));
    }

    let rig = Rig::new(None, FakeHttp::default()).await;
    let connection = connection(&rig, FakeBrowser::default());
    let cancelled = connection
        .finish(Ok(LoopbackSignInResult::Cancelled))
        .await
        .unwrap();
    assert_eq!(
        to_json(cancelled),
        json!({ "ok": false, "cancelled": true })
    );
    let failed = LoopbackSignInResult::Failed("access_denied".to_owned());
    let failed = connection.finish(Ok(failed)).await.unwrap();
    assert_eq!(
        to_json(failed),
        json!({ "ok": false, "error": "access_denied" })
    );
    assert!(
        connection
            .finish(Err(NetworkFailure::TimedOut.into()))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn lists_teams_with_their_links() {
    let teams = json!({ "nodes": [{ "id": "1", "key": "PLT", "name": "Platform" }], "pageInfo": { "hasNextPage": false } });
    let answers = vec![
        (200, json!({ "data": { "teams": teams } })),
        unauthenticated(),
    ];
    let rig = Rig::answering(&api_key("k"), answers).await;
    let connection = connection(&rig, FakeBrowser::default());
    let url = "https://linear.app/acme/team/PLT/all";
    let listed = connection.list_teams().await.unwrap();
    assert_eq!(
        to_json(listed),
        json!({ "teams": [{ "id": "1", "key": "PLT", "name": "Platform", "url": url }] })
    );
    let refused = connection.list_teams().await.unwrap();
    assert_eq!(
        to_json(refused),
        json!({ "teams": [], "error": "Authentication required" })
    );
}

/// From `linear-oauth.test.ts`. What a browser sign-in has in common is tested where it is.
#[tokio::test]
async fn trades_the_code_that_came_back_for_this_sign_in() {
    let (status, tokens) = new_tokens();
    let http = FakeHttp::answering([HttpResponse::whole(status, Vec::new(), tokens.to_string())]);
    let rig = Rig::new(None, http).await;
    let options =
        sign_in_options(rig.linear.account.clone(), Arc::new(FakeBrowser::default())).unwrap();
    let url = url::Url::parse(&(options.build_authorize_url)(37422).unwrap()).unwrap();
    let sent = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .unwrap()
            .1
            .into_owned()
    };
    let state = sent("state");
    let answer =
        |pairs: &[(&str, &str)]| (options.handle_callback)(&CallbackQuery::from_pairs(pairs));
    let state = ("state", state.as_str());
    assert_eq!(
        answer(&[("code", "forged"), ("state", "wrong")]),
        LoopbackAnswer::Ignore
    );
    assert_eq!(answer(&[state]), LoopbackAnswer::Ignore);
    assert_eq!(answer(&[state, ("code", "")]), LoopbackAnswer::Ignore);
    let denied = [
        state,
        ("error", "access_denied"),
        ("error_description", "The user denied access"),
    ];
    assert_eq!(
        answer(&denied[..2]),
        LoopbackAnswer::Error("access_denied".to_owned())
    );
    assert_eq!(
        answer(&denied),
        LoopbackAnswer::Error("The user denied access".to_owned())
    );
    assert_eq!(
        answer(&[state, ("code", "real")]),
        LoopbackAnswer::Done(Secret("real".to_owned()))
    );

    let tokens = (options.finish)(Secret("real".to_owned())).await.unwrap();
    assert_eq!(tokens.access_token, Secret("access-new".to_owned()));
    let body = rig.token_requests().remove(0);
    let form: Vec<(String, String)> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    assert_eq!(form[1], ("code".to_owned(), "real".to_owned()));
    assert_eq!(form[2].1, "http://127.0.0.1:37422/callback");
    let challenge =
        crate::js::encode_base64_url(&<sha2::Sha256 as sha2::Digest>::digest(&form[4].1));
    assert_eq!(challenge, sent("code_challenge"));
}

/// "Open the page again" must open the page of Linear's waiting sign-in, not another one.
// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn opens_the_waiting_page_again_when_asked() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    let browser = Arc::new(FakeBrowser::default());
    let sign_ins = LoopbackSignIns::default();
    let connection = LinearConnection::new(rig.linear.clone(), sign_ins.clone(), browser.clone());
    // Linear knows three ports beforehand. A test takes any free one.
    let account = rig.linear.account.clone();
    let mut options = sign_in_options(account, browser.clone()).unwrap();
    options.ports = crate::shared::loopback_sign_in::LoopbackPorts::Ephemeral;
    let waiting = sign_ins.run(options);
    let asked_again = async {
        while browser.opened().is_empty() {
            tokio::task::yield_now().await;
        }
        connection.reopen_sign_in().await.unwrap();
        connection.cancel_sign_in();
    };
    let limit = std::time::Duration::from_secs(30);
    let signing_in = async { tokio::join!(waiting, asked_again).0 };
    tokio::time::timeout(limit, signing_in)
        .await
        .unwrap()
        .unwrap();
    let opened = browser.opened();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0], opened[1]);
}

#[tokio::test]
async fn has_nothing_to_renew_before_anybody_signs_in() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    let now = rig.linear.account.clock.now_ms();
    assert_eq!(rig.linear.keep_sign_in_alive(now).await, Ok(()));
    assert!(rig.outside.http.requests().is_empty());
}

#[tokio::test]
async fn says_that_the_sign_in_came_through_the_browser() {
    let signed_in = browser("new", TOMORROW, NOW);
    let rig = Rig::answering(&signed_in, vec![viewer()]).await;
    let status = connection(&rig, FakeBrowser::default()).auth_status().await;
    assert_eq!(to_json(status)["kind"], "oauth");
}

#[tokio::test]
async fn writes_the_sign_in_again_when_the_secret_store_asks_for_it() {
    let rig = Rig::new(Some(&api_key("kept")), FakeHttp::default()).await;
    let written = rig.outside.store.encrypted().len();
    rig.outside
        .store
        .set(|state| state.should_re_encrypt = true);
    assert_eq!(rig.linear.credential().await, Some(api_key("kept")));
    assert_eq!(rig.outside.store.encrypted().len(), written + 1);
}

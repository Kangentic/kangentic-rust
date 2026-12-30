//! Compares every request to Jira, and what comes of it, with the original. Downloads, the saved file and the
//! sign-in in the browser are from the original's own tests, because a recording has none of them.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_boards_shared::error::{BoardError, NetworkFailure, ServiceError};
use kangentic_boards_shared::outside::HttpResponse;
use kangentic_boards_shared::shared::adapter::BoardAdapter;
use kangentic_boards_shared::shared::loopback_sign_in::{
    LoopbackAnswer, LoopbackSignInResult, LoopbackSignIns,
};
use kangentic_boards_shared::shared::sealed_token::SealedCallback;
use kangentic_boards_shared::shared::site_credential_store::SiteCredential;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{
    ExternalSource, FileAttachmentRef, JiraConnectMethod, JiraDetectSiteResult, JiraSignInInput,
    Number, Secret,
};
use serde_json::{Value, json};
use url::Url;

use super::accounts::{JiraTokens, is_refresh_unavailable, parse_token_answer};
use super::adapter::auth_status;
use super::client::{JiraClient, as_http_error};
use super::oauth::{
    answer_of, authorize_url, describe_error, finish, resolve_cloud_id, sign_in_options,
};
use super::*;
use crate::service::{is_sign_in_refused, server_label};
use crate::testing::{FakeHttp, NoBrowser, ServiceRig, already_imported, outcome, to_json};

const NOW: &str = "2026-11-17T12:00:00.000Z";
const FILE: &str = "/config/jira-credentials.json";
const CLOUD: &str = "https://acme.atlassian.net";

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn millisecond(moment: &str) -> i64 {
    moment.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

fn credential(stored: &Value) -> JiraCredential {
    JiraCredential::from_stored(stored).unwrap()
}

struct Rig {
    outside: ServiceRig,
    accounts: JiraAccounts,
}

impl Rig {
    async fn new(saved: &Value, http: FakeHttp) -> Self {
        Self::over(ServiceRig::at(NOW, http), saved).await
    }

    async fn over(outside: ServiceRig, saved: &Value) -> Self {
        let accounts = JiraAccounts::new(&outside.parts());
        for stored in saved.as_array().unwrap() {
            accounts.save(credential(stored)).await.unwrap();
        }
        Self { outside, accounts }
    }

    fn connection(&self) -> JiraConnection {
        let (accounts, browser) = (self.accounts.clone(), Arc::new(NoBrowser));
        JiraConnection::new(accounts, LoopbackSignIns::default(), browser)
    }

    async fn saved(&self) -> Vec<JiraCredential> {
        self.accounts.load().await.into_values().collect()
    }

    /// The requests, without those that renew.
    fn authorizations(&self) -> Vec<Option<String>> {
        let mut all = self.outside.http.authorizations();
        all.retain(Option::is_some);
        all
    }

    fn renewals(&self) -> usize {
        let requests = self.outside.http.requests();
        requests
            .iter()
            .filter(|request| request.url == "https://kangentic.com/oauth/jira/refresh")
            .count()
    }
}

/// `outcome`, with the fields the original's own error classes have.
fn told(result: Result<Value, BoardError>) -> Value {
    let mut told = outcome(result);
    let failure = &mut told["failure"];
    match failure["name"].as_str() {
        Some("JiraHttpError") => {
            failure.as_object_mut().unwrap().shift_remove("code");
        }
        Some("JiraRefreshRejectedError") => {
            failure.as_object_mut().unwrap().shift_remove("status");
        }
        Some("JiraRefreshUnavailableError") if failure["status"] == 0 => {
            failure["status"] = Value::Null
        }
        Some(_) => {}
        None => {
            told.as_object_mut().unwrap().shift_remove("failure");
        }
    }
    told
}

async fn step(rig: &Rig, adapter: &JiraAdapter, step: &Value) -> Result<Value, BoardError> {
    let given = step[1].as_str();
    let text = || given.unwrap();
    Ok(match step[0].as_str().unwrap() {
        "fetch" => {
            let find = already_imported(HashSet::from(["10001".to_owned()]));
            let input = serde_json::from_value(step[1].clone()).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "check" => to_json(adapter.check_cli(given, None).await?),
        "prepare" => {
            let source = adapter.prepare_source(text(), None).unwrap().await?;
            json!({ "label": source.label, "repository": source.repository })
        }
        "ids" => to_json(
            adapter
                .list_external_ids(ExternalSource::Jira, text(), None)
                .unwrap()
                .await?,
        ),
        "hydrate" => {
            let issues = serde_json::from_value(step[2].clone()).unwrap();
            to_json(adapter.hydrate_for_import(text(), issues).unwrap().await?)
        }
        "issue" => {
            let link = serde_json::from_value(step[1].clone()).unwrap();
            to_json(adapter.get_issue(&link).unwrap().await?)
        }
        "auth" => to_json(auth_status(&rig.accounts, given).await?),
        "detect" => {
            let JiraDetectSiteResult { site, deployment } =
                rig.connection().detect_site(text()).await?;
            json!({ "site": site, "deployment": deployment })
        }
        "cloud-id" => {
            let tokens = JiraTokens {
                access_token: Secret("access-1".to_owned()),
                refresh_token: Secret(String::new()),
                expires_at: String::new(),
            };
            to_json(resolve_cloud_id(&*rig.accounts.http, text(), &tokens).await?)
        }
        "connect" => {
            let input = serde_json::from_value(step[1].clone()).unwrap();
            let before = rig.outside.files.writes().len();
            let result = rig.connection().connect(&input).await?;
            let has_saved = rig.outside.files.writes().len() > before;
            let saved: Vec<_> = rig
                .saved()
                .await
                .pop()
                .into_iter()
                .filter(|_| has_saved)
                .collect();
            json!({ "result": result, "saved": saved })
        }
        method => panic!("{method}"),
    })
}

fn steps_of(case: &Case) -> Vec<Value> {
    case.argument(1)
}

/// The cases recorded in UTC, and those from a computer in New York, each with what it starts from.
async fn rigs_of(name: &str) -> Vec<(Case, Rig)> {
    let mut rigs = Vec::new();
    for (name, zone) in [
        (name.to_owned(), "UTC"),
        (format!("{name}-new-york"), "America/New_York"),
    ] {
        for case in cases(&name) {
            let http = FakeHttp::recorded(case.raw_argument(2).unwrap());
            let outside = ServiceRig::at(NOW, http).in_zone(zone);
            let rig = Rig::over(outside, case.raw_argument(0).unwrap()).await;
            rigs.push((case, rig));
        }
    }
    rigs
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    for (case, rig) in rigs_of("jira-requests").await {
        let adapter = JiraAdapter::new(rig.accounts.clone());
        let mut outcomes = Vec::new();
        for given in steps_of(&case) {
            let result = step(&rig, &adapter, &given).await;
            outcomes.push(told(result));
        }
        case.assert_returns(&json!({ "requests": rig.outside.http.written(), "steps": outcomes }));
        assert_eq!(rig.outside.http.unused_answers(), 0);
    }
}

#[tokio::test]
async fn renews_as_the_original_does() {
    for (case, rig) in rigs_of("jira-renewals").await {
        let mut outcomes = Vec::new();
        for step in steps_of(&case) {
            let result = match step[0].as_str().unwrap() {
                "keep" => {
                    let now = millisecond(step[1].as_str().unwrap());
                    rig.accounts
                        .keep_alive(Some(now))
                        .await
                        .map(|()| Value::Null)
                }
                "saved" => Ok(to_json(rig.saved().await)),
                _ => {
                    let force = step[2].as_bool().unwrap();
                    rig.accounts
                        .fresh(credential(&step[1]), force, None)
                        .await
                        .map(to_json)
                }
            };
            outcomes.push(told(result));
        }
        case.assert_returns(&json!({ "requests": rig.outside.http.written(), "steps": outcomes }));
        assert_eq!(rig.outside.http.unused_answers(), 0);
    }
}

#[tokio::test]
async fn reads_small_things_as_the_original_does() {
    for case in cases("jira-source") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        let with_label = |source: String| {
            let label = (URL_PARSER.build_label)(&source);
            (source, label)
        };
        case.assert_result(&parsed.map(with_label));
    }
    for case in cases("jira-site") {
        let site = site::normalize(&case.argument::<String>(0));
        case.assert_result(&site.map(|site| (site.clone(), server_label(&site).to_owned())));
    }
    for case in cases("jira-jql") {
        let (query, since, zone): (String, Option<String>, Option<String>) =
            (case.argument(0), case.argument(1), case.argument(2));
        let (condition, order_by) = jql::split_order_by(&query);
        let narrowed = jql::with_updated_since(&query, since.as_deref(), zone.as_deref());
        case.assert_returns(&(condition, order_by, narrowed));
    }
    for case in cases("jira-token-answer") {
        let tokens = parse_token_answer(&case.argument::<String>(0), millisecond(NOW));
        let written = |tokens: JiraTokens| {
            json!({
                "accessToken": tokens.access_token,
                "refreshToken": tokens.refresh_token,
                "expiresAt": tokens.expires_at,
            })
        };
        case.assert_result(&tokens.map(|tokens| tokens.map(written)));
    }
    for case in cases("jira-sign-in-error") {
        let description: Option<String> = case.argument(1);
        case.assert_returns(&describe_error(case.argument(0), description.as_deref()));
    }
    for case in cases("jira-authorize-url") {
        case.assert_result(&authorize_url(&case.argument::<String>(0)));
    }
    let rig = Rig::new(&json!([]), FakeHttp::default()).await;
    for case in cases("jira-client-urls") {
        let given = credential(case.raw_argument(0).unwrap());
        let client = JiraClient::for_new_sign_in(rig.accounts.clone(), given);
        let url: String = case.argument(1);
        let download = client.attachment_download_url("2/1", &url);
        case.assert_returns(&(
            client.fresh_authorization().await.unwrap(),
            client.owns_url(&url),
            download,
        ));
    }
}

fn oauth(site: &str, expires_at: &str) -> Value {
    json!({
        "site": site, "deployment": "cloud", "method": "oauth", "secret": "access-old",
        "refreshToken": "refresh-old", "expiresAt": expires_at, "cloudId": "cloud-123", "viaGateway": true,
        "account": "dana@acme.example", "savedAt": NOW,
    })
}

fn lapsed() -> Value {
    oauth(CLOUD, "2026-11-17T11:00:00.000Z")
}

fn api_token(site: &str) -> Value {
    json!({
        "site": site, "deployment": "cloud", "method": "api-token", "email": "dev@example.com",
        "secret": "token-value", "account": "dev@example.com", "savedAt": NOW,
    })
}

fn renewed() -> (u16, Value) {
    let tokens =
        json!({ "access_token": "access-new", "refresh_token": "refresh-new", "expires_in": 3600 });
    (200, tokens)
}

/// From `jira-oauth.test.ts`, as are the next ones about a sign-in in the browser.
#[tokio::test]
async fn clients_share_one_renewal() {
    let rig = Rig::new(&json!([lapsed()]), FakeHttp::answering([renewed()])).await;
    let fresh = || rig.accounts.fresh(credential(&lapsed()), false, None);
    let (first, second) = tokio::join!(fresh(), fresh());
    assert_eq!(first, second);
    assert_eq!(first.unwrap().secret, Secret("access-new".to_owned()));
    assert_eq!(
        fresh().await.unwrap().refresh_token,
        Some(Secret("refresh-new".to_owned()))
    );
    assert_eq!(rig.renewals(), 1);
}

#[tokio::test]
async fn a_sign_in_that_lands_during_a_renewal_stays() {
    let mut reconnected = lapsed();
    reconnected["refreshToken"] = json!("refresh-reconnected");
    for replacement in [api_token(CLOUD), reconnected] {
        let rig = Rig::new(&json!([lapsed()]), FakeHttp::default()).await;
        let answer = rig.outside.http.answer_later();
        let renewal = tokio::spawn({
            let accounts = rig.accounts.clone();
            async move { accounts.fresh(credential(&lapsed()), false, None).await }
        });
        while rig.renewals() == 0 {
            tokio::task::yield_now().await;
        }
        rig.accounts.save(credential(&replacement)).await.unwrap();
        answer
            .send(Ok(HttpResponse::whole(
                200,
                Vec::new(),
                renewed().1.to_string(),
            )))
            .unwrap_or_else(|_| panic!("the renewal ended"));
        let used = renewal.await.unwrap().unwrap();
        assert_eq!(used.secret, Secret("access-new".to_owned()));
        assert_eq!(rig.saved().await, [credential(&replacement)]);
    }
}

/// Jira refuses the old sign-in after the user has signed in again. The new one is not lost.
#[tokio::test]
async fn a_sign_in_that_lands_during_a_refused_renewal_stays() {
    let mut reconnected = lapsed();
    reconnected["refreshToken"] = json!("refresh-reconnected");
    let rig = Rig::new(&json!([lapsed()]), FakeHttp::default()).await;
    let answer = rig.outside.http.answer_later();
    let renewal = tokio::spawn({
        let accounts = rig.accounts.clone();
        async move { accounts.fresh(credential(&lapsed()), false, None).await }
    });
    while rig.renewals() == 0 {
        tokio::task::yield_now().await;
    }
    rig.accounts.save(credential(&reconnected)).await.unwrap();
    let refused = json!({ "error": "invalid_grant" }).to_string();
    answer
        .send(Ok(HttpResponse::whole(400, Vec::new(), refused)))
        .unwrap_or_else(|_| panic!("the renewal ended"));
    assert!(renewal.await.unwrap().is_err());
    assert_eq!(rig.saved().await, [credential(&reconnected)]);
}

#[tokio::test]
async fn goes_on_with_a_renewed_pair_that_could_not_be_saved() {
    let rig = Rig::new(&json!([lapsed()]), FakeHttp::answering([renewed()])).await;
    let fresh = |force| rig.accounts.fresh(credential(&lapsed()), force, None);
    rig.outside.store.refuse_next();
    assert!(fresh(false).await.is_err());
    assert_eq!(rig.saved().await, [credential(&lapsed())]);
    assert_eq!(
        fresh(true).await.unwrap().refresh_token,
        Some(Secret("refresh-new".to_owned()))
    );
    assert_eq!(rig.renewals(), 1);
}

/// The renewed pair belongs to a sign-in that is gone.
#[tokio::test]
async fn a_new_sign_in_ends_a_renewed_pair_that_could_not_be_saved() {
    let rig = Rig::new(
        &json!([lapsed()]),
        FakeHttp::answering([renewed(), renewed()]),
    )
    .await;
    let fresh = || rig.accounts.fresh(credential(&lapsed()), false, None);
    rig.outside.store.refuse_next();
    assert!(fresh().await.is_err());
    let mut reconnected = lapsed();
    reconnected["refreshToken"] = json!("refresh-reconnected");
    rig.accounts.save(credential(&reconnected)).await.unwrap();
    fresh().await.unwrap();
    let sent = rig
        .outside
        .http
        .requests()
        .into_iter()
        .map(|request| request.body);
    let expected = ["refresh-old", "refresh-reconnected"]
        .map(|token| Some(json!({ "refresh_token": token }).to_string()));
    assert_eq!(sent.collect::<Vec<_>>(), expected);
}

#[tokio::test]
async fn tries_every_site_before_it_tells_of_a_failure() {
    let old = |site: &str| {
        let mut stored = oauth(site, "2026-11-17T13:00:00.000Z");
        stored["savedAt"] = json!("2026-11-09T00:00:00.000Z");
        stored
    };
    let sites = json!([
        old("https://old.atlassian.net"),
        old("https://recent.atlassian.net")
    ]);
    let rig = Rig::new(&sites, FakeHttp::answering([renewed(), renewed()])).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    rig.outside.store.refuse_next();
    assert!(adapter.keep_sign_in_alive(None).unwrap().await.is_err());
    assert_eq!(rig.renewals(), 2);
    let saved: Vec<_> = rig
        .saved()
        .await
        .into_iter()
        .map(|saved| saved.secret.0)
        .collect();
    assert_eq!(saved, ["access-old", "access-new"]);
}

#[tokio::test]
async fn renews_once_when_jira_refuses_the_token() {
    let current = || oauth(CLOUD, "2026-11-17T13:00:00.000Z");
    let myself = || (200, json!({ "emailAddress": "dana@acme.example" }));
    let answers = [(401, json!({})), renewed(), myself()];
    let rig = Rig::new(&json!([current()]), FakeHttp::answering(answers)).await;
    let client = JiraClient::new(rig.accounts.clone(), credential(&current()));
    assert_eq!(client.myself().await, Ok(myself().1));
    let bearer = |token: &str| Some(format!("Bearer {token}"));
    assert_eq!(
        rig.authorizations(),
        [bearer("access-old"), bearer("access-new")]
    );
    assert_eq!(rig.saved().await[0].secret, Secret("access-new".to_owned()));

    // The second is refused only after the first has renewed.
    let rig = Rig::new(&json!([current()]), FakeHttp::default()).await;
    let client = JiraClient::new(rig.accounts.clone(), credential(&current()));
    let answer =
        |status: u16, body: Value| Ok(HttpResponse::whole(status, Vec::new(), body.to_string()));
    let answers: Vec<_> = (0..5).map(|_| rig.outside.http.answer_later()).collect();
    let order = async {
        let mut answers = answers.into_iter();
        let (first, second) = (answers.next().unwrap(), answers.next().unwrap());
        assert!(first.send(answer(401, json!({}))).is_ok());
        assert!(
            answers
                .next()
                .unwrap()
                .send(answer(200, renewed().1))
                .is_ok()
        );
        assert!(
            answers
                .next()
                .unwrap()
                .send(answer(200, myself().1))
                .is_ok()
        );
        while rig.outside.http.requests().len() < 4 {
            tokio::task::yield_now().await;
        }
        assert!(second.send(answer(401, json!({}))).is_ok());
        assert!(
            answers
                .next()
                .unwrap()
                .send(answer(200, myself().1))
                .is_ok()
        );
    };
    let (first, second, ()) = tokio::join!(client.myself(), client.myself(), order);
    assert!(first.is_ok() && second.is_ok());
    assert_eq!(rig.renewals(), 1);
}

#[tokio::test]
async fn a_renewal_without_an_answer_is_no_refusal() {
    let log = kangentic_port_fixtures::Log::listen();
    for failure in [
        None,
        Some(NetworkFailure::Failed { code: None }),
        Some(NetworkFailure::TimedOut),
    ] {
        let down = || {
            let answer = HttpResponse::whole(502, Vec::new(), "{}");
            FakeHttp::with([failure.clone().map_or(Ok(answer), Err)])
        };
        let rig = Rig::new(&json!([lapsed()]), down()).await;
        let client = JiraClient::new(rig.accounts.clone(), credential(&lapsed()));
        let error = client.myself().await.unwrap_err();
        assert!(is_refresh_unavailable(&error) && as_http_error(&error).is_none());
        assert_eq!(rig.saved().await, [credential(&lapsed())]);

        let rig = Rig::new(&json!([lapsed()]), down()).await;
        let link = json!({
            "tracker": "jira", "issueId": "ENG-1", "displayId": "ENG-1", "repository": CLOUD,
            "url": format!("{CLOUD}/browse/ENG-1"),
        });
        let link = serde_json::from_value(link).unwrap();
        let adapter = JiraAdapter::new(rig.accounts.clone());
        let looked_up = adapter.get_issue(&link).unwrap().await;
        assert_eq!(
            to_json(looked_up.unwrap()),
            json!({ "status": "unavailable" })
        );
    }
    let named = [
        "DEBUG",
        "the renewal of a Jira sign-in got no answer",
        "error=",
    ];
    log.assert_says(&named, &["refresh-old", "access-old"]);
}

#[tokio::test]
async fn finds_nothing_while_the_network_is_down() {
    let link = json!({
        "tracker": "jira", "issueId": "ENG-1", "displayId": "ENG-1", "repository": CLOUD,
        "url": format!("{CLOUD}/browse/ENG-1"),
    });
    let link = serde_json::from_value(link).unwrap();
    let not_found = NetworkFailure::Failed {
        code: Some("ENOTFOUND".to_owned()),
    };
    let nameless = NetworkFailure::Failed { code: None };
    for (failure, is_told) in [
        (not_found, true),
        (NetworkFailure::TimedOut, true),
        // A failure with no name is a defect, for the caller to report.
        (nameless, false),
    ] {
        let rig = Rig::new(
            &json!([api_token(CLOUD)]),
            FakeHttp::with([Err(failure.clone())]),
        )
        .await;
        let adapter = JiraAdapter::new(rig.accounts.clone());
        let looked_up = adapter.get_issue(&link).unwrap().await.map(to_json);
        let expected = if is_told {
            Ok(json!({ "status": "unavailable" }))
        } else {
            Err(failure.into())
        };
        assert_eq!(looked_up, expected);
    }
}

#[tokio::test]
async fn a_refused_renewal_is_a_refused_sign_in() {
    let refused = || FakeHttp::answering([(400, json!({ "error": "invalid_grant" }))]);
    let rig = Rig::new(&json!([lapsed()]), refused()).await;
    let client = JiraClient::new(rig.accounts.clone(), credential(&lapsed()));
    let error = client.myself().await.unwrap_err();
    assert_eq!(as_http_error(&error).unwrap().status, 401);

    let rig = Rig::new(&json!([lapsed()]), refused()).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    let source = format!("{CLOUD}::board::12");
    let error = adapter
        .prepare_source(&source, None)
        .unwrap()
        .await
        .unwrap_err();
    assert!(is_sign_in_refused(&error));
    assert_eq!(error.to_string(), "Jira rejected the saved token.");
}

fn file(url: &str, external_ref: Option<&str>) -> FileAttachmentRef {
    FileAttachmentRef {
        url: url.to_owned(),
        filename: "trace.pdf".to_owned(),
        size_bytes: Number::new(1.0),
        external_ref: external_ref.map(str::to_owned),
    }
}

/// From `jira-adapter.test.ts`, as is the next one.
#[tokio::test]
async fn shows_the_sign_in_only_to_its_own_site() {
    let own = format!("{CLOUD}/rest/api/3/attachment/content/20001");
    let (foreign, cleartext) = (
        "https://elsewhere.example/x.png",
        "http://acme.atlassian.net/x.png",
    );
    let basic = Some("Basic ZGV2QGV4YW1wbGUuY29tOnRva2VuLXZhbHVl".to_owned());
    let answers = || ["one", "two", "three"].map(|body| (200, json!(body)));

    let rig = Rig::new(&json!([api_token(CLOUD)]), FakeHttp::answering(answers())).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    let text = format!("![a]({own}) ![b]({foreign}) ![c]({cleartext})");
    let downloads = adapter.download_images(&text).await.unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (3, 0)
    );
    assert_eq!(
        rig.outside.http.authorizations(),
        [basic.clone(), None, None]
    );

    let rig = Rig::new(&json!([api_token(CLOUD)]), FakeHttp::answering(answers())).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    let files = [
        file(&own, Some("20001")),
        file(foreign, Some("20002")),
        file(cleartext, Some("20003")),
    ];
    let downloads = adapter
        .download_file_attachments(&files)
        .unwrap()
        .await
        .unwrap();
    // By the name of the file, whatever the server says it is.
    assert_eq!(downloads.attachments[0].media_type, "application/pdf");
    assert_eq!(rig.outside.http.authorizations(), [basic, None, None]);
    let urls: Vec<_> = rig
        .outside
        .http
        .requests()
        .into_iter()
        .map(|request| request.url)
        .collect();
    assert_eq!(
        urls,
        [format!("{own}?redirect=false").as_str(), foreign, cleartext]
    );
    assert_eq!(
        adapter
            .download_images("no images")
            .await
            .unwrap()
            .skipped_count,
        0
    );
}

#[tokio::test]
async fn downloads_with_a_renewed_sign_in_or_not_at_all() {
    let files = [file(
        &format!("{CLOUD}/rest/api/3/attachment/content/1"),
        Some("1"),
    )];
    let answers = [renewed(), (200, json!("bytes"))];
    let rig = Rig::new(&json!([lapsed()]), FakeHttp::answering(answers)).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    adapter
        .download_file_attachments(&files)
        .unwrap()
        .await
        .unwrap();
    assert_eq!(rig.authorizations(), [Some("Bearer access-new".to_owned())]);

    // The original does not count the file as skipped: the whole call fails.
    let rig = Rig::new(&json!([lapsed()]), FakeHttp::answering([(502, json!({}))])).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    let failed = adapter.download_file_attachments(&files).unwrap().await;
    assert!(is_refresh_unavailable(&failed.unwrap_err()));
}

/// From `jira-credential-store.test.ts`.
#[tokio::test]
async fn reads_every_whole_sign_in_of_the_file() {
    let mut sites = json!({ "https://token": api_token("https://token"), "https://oauth": oauth("https://oauth", NOW) });
    let mut break_one = |site: &str, stored: Value, field: &str, value: Value| {
        let mut stored = stored;
        stored["site"] = json!(site);
        stored[field] = value;
        sites[site] = stored;
    };
    break_one("https://a", api_token(""), "secret", json!(""));
    break_one("https://b", api_token(""), "deployment", json!("server"));
    break_one("https://c", oauth("", NOW), "refreshToken", json!(""));
    break_one("https://d", oauth("", NOW), "expiresAt", Value::Null);
    break_one("https://e", oauth("", NOW), "cloudId", json!(""));
    sites["https://f"] = json!("nope");

    let rig = Rig::new(&json!([]), FakeHttp::default()).await;
    let vault = rig.outside.parts().vault;
    let encrypted = vault
        .encrypt(&json!({ "sites": sites }).to_string())
        .await
        .unwrap();
    rig.outside
        .files
        .put(FILE, &json!({ "encrypted": encrypted }).to_string());
    let saved = rig.saved().await;
    // Written back as the Electron app wrote it.
    assert_eq!(
        to_json(&saved),
        json!([api_token("https://token"), oauth("https://oauth", NOW)])
    );
    rig.accounts
        .save(credential(&api_token("https://new")))
        .await
        .unwrap();
    assert_eq!(rig.saved().await.len(), 3);
    assert_eq!(rig.outside.files.writes(), ["jira_credential"]);
}

#[tokio::test]
async fn a_site_that_cannot_be_reached_is_told_with_its_reason() {
    let input = json!({ "site": "jira.example.cmo", "method": "pat", "secret": "token" });
    let input = serde_json::from_value(input).unwrap();
    let not_found = NetworkFailure::Failed {
        code: Some("ENOTFOUND".to_owned()),
    };
    for (failure, detail) in [
        (not_found, "ENOTFOUND"),
        (NetworkFailure::TimedOut, "ETIMEDOUT"),
    ] {
        let http = FakeHttp::with([Err(failure.clone()), Err(failure)]);
        let rig = Rig::new(&json!([]), http).await;
        let result = rig.connection().connect(&input).await.unwrap();
        let expected = json!({ "ok": false, "code": "unreachable", "site": "jira.example.cmo", "detail": detail });
        assert_eq!(to_json(result), expected);
        assert!(rig.saved().await.is_empty());
    }
}

fn tokens() -> JiraTokens {
    let answer =
        json!({ "access_token": "access-1", "refresh_token": "refresh-1", "expires_in": 3600 });
    parse_token_answer(&answer.to_string(), millisecond(NOW))
        .unwrap()
        .unwrap()
}

/// From `jira-oauth.test.ts`, as are the next ones. The original runs them through its web server, which the
/// crate that has the server tests.
#[tokio::test(start_paused = true)]
async fn checks_a_browser_sign_in_before_it_is_kept() {
    let resources = || (200, json!([{ "id": "cloud-123", "url": CLOUD }]));
    let tenant = || (200, json!({ "cloudId": "cloud-123" }));
    let myself = |body: Value| [resources(), tenant(), (200, body)];
    let check = async |answers: Vec<(u16, Value)>| {
        // An old sign-in is there, which must not be renewed for the new one.
        let rig = Rig::new(&json!([lapsed()]), FakeHttp::answering(answers)).await;
        let checked = finish(&rig.accounts, CLOUD, tokens()).await;
        assert_eq!((rig.renewals(), rig.outside.http.unused_answers()), (0, 0));
        assert_eq!(rig.saved().await, [credential(&lapsed())]);
        checked
    };
    for (body, account) in [
        (
            json!({ "emailAddress": "dana@acme.example", "displayName": "Dana" }),
            "dana@acme.example",
        ),
        (json!({ "displayName": "Dana", "name": "dana" }), "Dana"),
        (json!({ "name": "dana" }), "dana"),
        (json!({}), "acme.atlassian.net"),
    ] {
        let checked = check(myself(body).to_vec()).await.unwrap();
        let expected = json!({
            "site": CLOUD, "deployment": "cloud", "method": "oauth", "secret": "access-1",
            "refreshToken": "refresh-1", "expiresAt": "2026-11-17T13:00:00.000Z", "cloudId": "cloud-123",
            "viaGateway": true, "account": account, "savedAt": NOW,
        });
        assert_eq!(to_json(checked), expected);
    }
    let cannot_open = "This sign-in can't open acme.atlassian.net.";
    let no_answer = "Atlassian didn't answer the sign-in.";
    let other = (
        200,
        json!([{ "id": "other", "url": "https://other.atlassian.net" }]),
    );
    let refusing = |status: u16| vec![(status, json!({}))];
    for (answers, text) in [
        (vec![other, tenant()], cannot_open),
        (refusing(401), cannot_open),
        (refusing(403), cannot_open),
        (vec![resources(), tenant(), (401, json!({}))], cannot_open),
        (refusing(429), no_answer),
        (refusing(500), no_answer),
        (refusing(503), no_answer),
    ] {
        assert_eq!(
            check(answers).await,
            Err(BoardError::SignInFailed(text.to_owned()))
        );
    }
    let error = check(refusing(404)).await.unwrap_err();
    assert_eq!(as_http_error(&error).unwrap().status, 404);

    let unreached = async |failure: NetworkFailure| {
        let rig = Rig::new(&json!([]), FakeHttp::with([Err(failure)])).await;
        finish(&rig.accounts, CLOUD, tokens()).await
    };
    let coded = |code: &str| NetworkFailure::Failed {
        code: Some(code.to_owned()),
    };
    for failure in [coded("ENOTFOUND"), coded("UND_ERR_SOCKET")] {
        let expected = BoardError::SignInFailed(no_answer.to_owned());
        assert_eq!(unreached(failure).await, Err(expected));
    }
    // The original's `isNetworkFailure` counts neither a timeout, nor too many redirects, nor a
    // certificate for another name.
    for failure in [
        NetworkFailure::TimedOut,
        NetworkFailure::Failed { code: None },
        coded("ERR_TLS_CERT_ALTNAME_INVALID"),
    ] {
        assert_eq!(unreached(failure.clone()).await, Err(failure.into()));
    }
}

#[tokio::test]
async fn reads_what_the_browser_brings() {
    let now = millisecond(NOW);
    let error = |code: &str, description: Option<&str>| SealedCallback::Error {
        code: code.to_owned(),
        description: description.map(str::to_owned),
    };
    let opened = |answer: Value| SealedCallback::Opened(Secret(answer.to_string()));
    let whole =
        json!({ "access_token": "access-1", "refresh_token": "refresh-1", "expires_in": 3600 });
    let service_failed = "Kangentic's sign-in service failed.";
    let failed = |text: &str| LoopbackAnswer::Error(text.to_owned());
    for (callback, expected) in [
        (SealedCallback::Ignore, LoopbackAnswer::Ignore),
        (opened(whole), LoopbackAnswer::Done(tokens())),
        (
            opened(json!({ "access_token": "access-1", "expires_in": 3600 })),
            failed("Atlassian's answer had no refresh token."),
        ),
        (
            opened(json!({ "access_token": "a", "refresh_token": "r", "expires_in": 1e300 })),
            LoopbackAnswer::Ignore,
        ),
        (SealedCallback::Unopened, failed(service_failed)),
        (error("server_error", None), failed(service_failed)),
        (error("access_denied", Some("No.")), failed("No.")),
    ] {
        assert_eq!(answer_of(callback, now), expected);
    }

    let rig = Rig::new(&json!([]), FakeHttp::default()).await;
    let browser = Arc::new(NoBrowser);
    let options = sign_in_options(rig.accounts.clone(), CLOUD.to_owned(), browser).unwrap();
    let page = Url::parse(&(options.build_authorize_url)(50_000).unwrap()).unwrap();
    let state = page
        .query_pairs()
        .find(|(name, _)| name == "state")
        .unwrap()
        .1;
    assert!(!state.is_empty());
    assert_eq!(
        (options.path, options.time_limit.as_secs()),
        ("/jira/callback", 300)
    );
}

#[tokio::test]
async fn saves_a_browser_sign_in_only_when_it_worked() {
    let rig = Rig::new(&json!([]), FakeHttp::default()).await;
    let connection = rig.connection();
    let signed_in = |result| connection.finish(result);
    let cancelled = signed_in(LoopbackSignInResult::Cancelled).await.unwrap();
    assert_eq!(
        to_json(cancelled),
        json!({ "ok": false, "cancelled": true })
    );
    let text = "Atlassian sign-in timed out.";
    let failed = signed_in(LoopbackSignInResult::Failed(text.to_owned()))
        .await
        .unwrap();
    assert_eq!(
        to_json(failed),
        json!({ "ok": false, "cancelled": false, "error": text })
    );
    assert!(rig.saved().await.is_empty());

    let done = LoopbackSignInResult::Done(credential(&lapsed()));
    let expected =
        json!({ "ok": true, "site": "acme.atlassian.net", "account": "dana@acme.example" });
    assert_eq!(to_json(signed_in(done).await.unwrap()), expected);
    assert_eq!(rig.saved().await, [credential(&lapsed())]);

    let input = JiraSignInInput {
        site: "not a site".to_owned(),
    };
    assert!(connection.sign_in(&input).await.unwrap_err().is_refusal());
}

#[test]
fn keeps_every_secret_out_of_a_log() {
    let saved = credential(&lapsed());
    assert_eq!(saved.method, JiraConnectMethod::Oauth);
    let shown = format!("{saved:?} {:?}", tokens());
    for secret in ["access-old", "refresh-old", "access-1", "refresh-1"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    let error: BoardError = ServiceError {
        name: "SignInRefusedError",
        message: String::new(),
        status: 401,
        code: None,
        retry_after_ms: None,
    }
    .into();
    assert!(is_sign_in_refused(&error) && !is_sign_in_refused(&BoardError::refusal("no")));
}

/// What the import dialog shows of this board, and what a board that lacks a feature says of it.
#[tokio::test]
async fn says_of_itself_what_the_original_says() {
    let rig = Rig::new(&json!([]), FakeHttp::default()).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    assert_eq!(
        (adapter.display_name(), adapter.icon()),
        ("Jira", "square-kanban")
    );
    assert!(adapter.work_item_type_is_item_type());
}

/// "Open the page again" must open the page of this service's waiting sign-in, not another one.
// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn opens_the_waiting_page_again_when_asked() {
    let rig = Rig::new(&json!([]), FakeHttp::default()).await;
    let browser = Arc::new(crate::testing::KeptBrowser::default());
    let (accounts, shown) = (rig.accounts.clone(), browser.clone());
    let connection = JiraConnection::new(accounts, LoopbackSignIns::default(), shown);
    let input = JiraSignInInput {
        site: CLOUD.to_owned(),
    };
    let asked_again = async {
        while browser.opened().is_empty() {
            tokio::task::yield_now().await;
        }
        connection.reopen_sign_in().await.unwrap();
        connection.cancel_sign_in();
    };
    let signing_in = async { tokio::join!(connection.sign_in(&input), asked_again).0 };
    let limit = std::time::Duration::from_secs(30);
    tokio::time::timeout(limit, signing_in)
        .await
        .unwrap()
        .unwrap();
    let opened = browser.opened();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0], opened[1]);
}

/// Any page can call the port a sign-in waits on. What it sends must not sign the user in or end the wait.
#[tokio::test]
async fn takes_no_answer_that_is_not_sealed_for_this_sign_in() {
    use kangentic_boards_shared::shared::loopback_sign_in::CallbackQuery;

    let answers = FakeHttp::answering([(401, json!({}))]);
    let rig = Rig::new(&json!([]), answers).await;
    let (accounts, site) = (rig.accounts.clone(), CLOUD.to_owned());
    let options = sign_in_options(accounts, site, Arc::new(NoBrowser)).unwrap();
    let forged = CallbackQuery::from_pairs(&[("state", "wrong"), ("payload", "forged")]);
    assert_eq!((options.handle_callback)(&forged), LoopbackAnswer::Ignore);
    let refused = (options.finish)(tokens()).await;
    assert!(
        matches!(refused, Err(BoardError::SignInFailed(_))),
        "{refused:?}"
    );
    assert!(rig.saved().await.is_empty());
}

#[tokio::test]
async fn the_connection_says_who_is_signed_in() {
    let rig = Rig::new(&json!([api_token(CLOUD)]), FakeHttp::default()).await;
    let board = format!("{CLOUD}::board::12");
    let asked = rig.connection().auth_status(Some(&board)).await.unwrap();
    assert_eq!(to_json(asked)["connected"], true);
    let nobody = Rig::new(&json!([]), FakeHttp::default()).await;
    let asked = nobody.connection().auth_status(Some(&board)).await.unwrap();
    assert_eq!(to_json(asked)["connected"], false);
}

/// A page that is not Jira's answer, such as one of a proxy, must not end as a saved sign-in.
#[tokio::test]
async fn saves_nothing_when_what_answers_is_no_jira() {
    let page = || HttpResponse::whole(200, Vec::new(), "<html>");
    let rig = Rig::new(&json!([]), FakeHttp::with([Ok(page()), Ok(page())])).await;
    let input = serde_json::from_value(json!({
        "method": "api-token", "site": CLOUD, "email": "dev@example.com", "secret": "token-value",
    }))
    .unwrap();
    let told = to_json(rig.connection().connect(&input).await.unwrap());
    assert_eq!(told["ok"], false, "{told}");
    assert!(rig.saved().await.is_empty());
}

/// The import still lists the issues, under the statuses of Jira instead of the columns of the board.
#[tokio::test]
async fn goes_on_with_a_board_whose_columns_it_cannot_read() {
    let refused = || (400, json!({ "errorMessages": ["private board"] }));
    let http = FakeHttp::answering([refused(), refused()]);
    let rig = Rig::new(&json!([api_token(CLOUD)]), http).await;
    let adapter = JiraAdapter::new(rig.accounts.clone());
    let input = json!({
        "source": "jira", "repository": format!("{CLOUD}::board::12"), "page": 1, "perPage": 20,
    });
    let input = serde_json::from_value(input).unwrap();
    let log = kangentic_port_fixtures::Log::listen();
    let find = already_imported(HashSet::new());
    // What Jira says to the next request does not matter here.
    let _ = adapter.fetch(&input, find, None).await;
    assert!(rig.outside.http.requests().len() > 1);
    let named = ["WARN", "board configuration unavailable", "error="];
    log.assert_says(&named, &["token-value", "private board"]);
}

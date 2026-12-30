//! Compares every request to Bitbucket, and what comes of it, with the original. Downloads, what is remembered
//! of the saved file and failures of the network are from the original's own tests, because a recording has none
//! of them.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::outside::HttpResponse;
use kangentic_boards_shared::shared::adapter::BoardAdapter;
use kangentic_boards_shared::shared::loopback_sign_in::{
    LoopbackAnswer, LoopbackSignInResult, LoopbackSignIns,
};
use kangentic_boards_shared::shared::sealed_token::SealedCallback;
use kangentic_boards_shared::shared::site_credential_store::SiteCredential;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::Secret;
use serde_json::{Value, json};
use url::Url;

use super::accounts::{BitbucketTokens, parse_token_answer};
use super::adapter::auth_status;
use super::oauth::{answer_of, authorize_url, describe_error, sign_in_options};
use super::*;
use crate::testing::{FakeHttp, NoBrowser, ServiceRig, already_imported, outcome, to_json};

const NOW: &str = "2026-11-17T12:00:00.000Z";
const ORG: &str = "https://bitbucket.org";
const OWN: &str = "https://git.example.com/stash";

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn millisecond(moment: &str) -> i64 {
    moment.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

fn credential(stored: &Value) -> BitbucketCredential {
    BitbucketCredential::from_stored(stored).unwrap()
}

struct Rig {
    outside: ServiceRig,
    accounts: BitbucketAccounts,
    adapter: BitbucketAdapter,
    connection: BitbucketConnection,
}

impl Rig {
    async fn new(saved: &[Value], http: FakeHttp) -> Self {
        let outside = ServiceRig::at(NOW, http);
        let accounts = bitbucket_accounts(&outside.parts());
        for stored in saved {
            accounts.save(credential(stored)).await.unwrap();
        }
        let sign_ins = LoopbackSignIns::default();
        Self {
            adapter: BitbucketAdapter::new(accounts.clone()),
            connection: BitbucketConnection::new(accounts.clone(), sign_ins, Arc::new(NoBrowser)),
            outside,
            accounts,
        }
    }

    async fn saved(&self) -> Vec<BitbucketCredential> {
        self.accounts.load().await.into_values().collect()
    }

    fn urls(&self) -> Vec<String> {
        let requests = self.outside.http.requests();
        requests.into_iter().map(|request| request.url).collect()
    }
}

fn signed_in(result: &Value) -> LoopbackSignInResult<BitbucketTokens> {
    if result["cancelled"] == true {
        return LoopbackSignInResult::Cancelled;
    }
    if let Some(error) = result["error"].as_str() {
        return LoopbackSignInResult::Failed(error.to_owned());
    }
    let text = |key: &str| result["value"][key].as_str().unwrap().to_owned();
    LoopbackSignInResult::Done(BitbucketTokens {
        access_token: Secret(text("accessToken")),
        refresh_token: Secret(text("refreshToken")),
        expires_at: text("expiresAt"),
    })
}

/// A query as the original writes it, where a list repeats its name.
fn query_of(query: &Value) -> Vec<(&str, String)> {
    let text = |value: &Value| {
        value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned)
    };
    let mut pairs = Vec::new();
    for (name, value) in query.as_object().into_iter().flatten() {
        match value {
            Value::Array(values) => {
                pairs.extend(values.iter().map(|value| (name.as_str(), text(value))))
            }
            value => pairs.push((name.as_str(), text(value))),
        }
    }
    pairs
}

async fn step(rig: &Rig, step: &[Value]) -> Result<Value, BoardError> {
    let given = |index: usize| step.get(index).cloned().unwrap_or_default();
    let (first, second, third) = (given(1), given(2), given(3));
    let given = first.as_str();
    let text = given.unwrap_or_default();
    let (accounts, adapter) = (&rig.accounts, &rig.adapter);
    let client = async || {
        let saved = accounts.load().await;
        BitbucketClient::new(accounts, saved.values().next().unwrap())
    };
    let query = query_of(&second);
    Ok(match step[0].as_str().unwrap() {
        "fetch" => {
            let find = already_imported(HashSet::from(["bitbucket.org:acme/web#7".to_owned()]));
            let input = serde_json::from_value(first).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "check" => to_json(adapter.check_cli(given, None).await?),
        "prepare" => {
            let source = adapter.prepare_source(text, None).unwrap().await?;
            assert!(source.scope_kind.is_none());
            let mut told = json!({ "label": source.label, "repository": source.repository });
            if let Some(host) = source.host {
                told["host"] = json!(host);
            }
            told
        }
        "auth" => to_json(auth_status(accounts, given).await?),
        "issue" => {
            let link = serde_json::from_value(first).unwrap();
            to_json(adapter.get_issue(&link).unwrap().await?)
        }
        "keep" => {
            let now = Some(millisecond(text));
            adapter.keep_sign_in_alive(now).unwrap().await?;
            Value::Null
        }
        "fresh" => {
            let (force, now) = (second.as_bool().unwrap(), millisecond(NOW));
            to_json(accounts.fresh_at(credential(&first), force, now).await?)
        }
        "saved" => to_json(rig.saved().await),
        "detect" => to_json(rig.connection.detect_server(text).await?),
        "connect" => {
            let input = serde_json::from_value(first).unwrap();
            to_json(rig.connection.connect_token(&input).await?)
        }
        "sign-in" => to_json(rig.connection.finish(signed_in(&first)).await?),
        "paginate" => {
            let most = third.as_u64().map(|most| most as usize);
            to_json(client().await.paginate(text, &query, most).await?)
        }
        "request" => {
            let answer = client().await.request(text, &query).await?;
            let user = answer.header("X-AUSERNAME");
            json!({ "data": answer.data, "status": answer.status, "user": user })
        }
        "on-site" => client().await.request_on_site(text, &query).await?.data,
        "send" => client().await.send(text, &second).await?,
        "text" => to_json(client().await.request_text(text).await?),
        "about" => {
            let client = client().await;
            json!([
                client.site(),
                client.is_cloud(),
                client.api_base(),
                client.host_label()
            ])
        }
        method => panic!("{method}"),
    })
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    let names = ["bitbucket-requests", "bitbucket-renewals"];
    for case in names.into_iter().flat_map(cases) {
        let http = FakeHttp::recorded(case.raw_argument(2).unwrap());
        let rig = Rig::new(&case.argument::<Vec<Value>>(0), http).await;
        let mut outcomes = Vec::new();
        for given in case.argument::<Vec<Vec<Value>>>(1) {
            outcomes.push(outcome(step(&rig, &given).await));
        }
        case.assert_returns(&json!({ "requests": rig.outside.http.written(), "steps": outcomes }));
        let steps = case.raw_argument(1);
        assert_eq!(rig.outside.http.unused_answers(), 0, "{steps:?}");
    }
}

#[test]
fn reads_small_things_as_the_original_does() {
    for case in cases("bitbucket-source") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        case.assert_result(&parsed.map(|repository| {
            let label = (URL_PARSER.build_label)(&repository);
            let source = BitbucketSource::decode(&repository).unwrap();
            (repository, label, source.web_url(), source.route())
        }));
    }
    for case in cases("bitbucket-label") {
        case.assert_returns(&(URL_PARSER.build_label)(&case.argument::<String>(0)));
    }
    for case in cases("bitbucket-project-key") {
        case.assert_returns(&project_key_of(&case.argument::<String>(0)));
    }
    for case in cases("bitbucket-token-answer") {
        let tokens = parse_token_answer(&case.argument::<String>(0), case.argument(1));
        let written = |tokens: BitbucketTokens| {
            json!({
                "accessToken": tokens.access_token, "refreshToken": tokens.refresh_token,
                "expiresAt": tokens.expires_at,
            })
        };
        case.assert_result(&tokens.map(|tokens| tokens.map(written)));
    }
    for case in cases("bitbucket-sign-in-error") {
        let description: Option<String> = case.argument(1);
        case.assert_returns(&describe_error(case.argument(0), description.as_deref()));
    }
    for case in cases("bitbucket-authorize-url") {
        case.assert_result(&authorize_url(&case.argument::<String>(0)));
    }
}

fn own(site: &str) -> Value {
    json!({ "site": site, "method": "http-token", "secret": "server-1", "account": "dana", "savedAt": NOW })
}

fn oauth() -> Value {
    json!({
        "site": ORG, "method": "oauth", "secret": "access-old", "refreshToken": "refresh-old",
        "expiresAt": "2026-11-17T12:01:00.000Z", "account": "Dana", "savedAt": NOW,
    })
}

fn renewed() -> (u16, Value) {
    let tokens =
        json!({ "access_token": "access-new", "refresh_token": "refresh-new", "expires_in": 7200 });
    (200, tokens)
}

fn not_found() -> NetworkFailure {
    NetworkFailure::Failed {
        code: Some("ENOTFOUND".to_owned()),
    }
}

/// From `bitbucket-credential-store.test.ts`, as is the next one.
#[tokio::test]
async fn knows_the_first_server_of_every_name() {
    let (first, second) = ("https://git.example.com/a", "https://git.example.com/b");
    let odd = "https://Bitbucket.Example.com:7990/context";
    let rig = Rig::new(&[own(first), own(second), own(odd)], FakeHttp::default()).await;
    let expected = [("git.example.com", first), ("bitbucket.example.com", odd)];
    let expected = expected.map(|(host, site)| (host.to_owned(), site.to_owned()));
    assert_eq!(connected_by_host(&rig.accounts), expected.clone().into());

    let accounts = bitbucket_accounts(&rig.outside.parts());
    assert!(connected_by_host(&accounts).is_empty());
    accounts.warm().await;
    assert_eq!(connected_by_host(&accounts), expected.into());
}

#[tokio::test]
async fn reads_every_whole_sign_in_of_the_file() {
    let mut sites = json!({ OWN: own(OWN), ORG: oauth() });
    for (site, field, value) in [
        ("https://a", "method", json!("api-token")),
        ("https://b", "secret", json!("")),
        ("https://c", "site", json!("")),
        ("https://d", "method", json!("password")),
    ] {
        let mut broken = own(site);
        broken[field] = value;
        sites[site] = broken;
    }
    let mut empty_email = own("https://e");
    empty_email["method"] = json!("api-token");
    empty_email["email"] = json!("");
    sites["https://e"] = empty_email;
    let rig = Rig::new(&[], FakeHttp::default()).await;
    let vault = rig.outside.parts().vault;
    let text = json!({ "sites": sites }).to_string();
    let encrypted = vault.encrypt(&text).await.unwrap();
    let file = json!({ "encrypted": encrypted }).to_string();
    rig.outside
        .files
        .put("/config/bitbucket-credentials.json", &file);
    // Written back as the Electron app wrote it.
    assert_eq!(to_json(rig.saved().await), json!([own(OWN), oauth()]));
    let mut pasted = own(ORG);
    pasted["method"] = json!("api-token");
    pasted["email"] = json!("dana@example.com");
    rig.accounts.save(credential(&pasted)).await.unwrap();
    assert_eq!(
        rig.saved().await,
        [credential(&own(OWN)), credential(&pasted)]
    );
    assert_eq!(rig.outside.files.writes(), ["bitbucket_credential"]);
}

/// From `bitbucket-instance.test.ts` and `bitbucket-adapter.test.ts`.
#[tokio::test]
async fn a_server_that_does_not_answer_is_asked_again() {
    let properties = json!({ "version": "8.19.4", "displayName": "Bitbucket" });
    let is_there = || Ok(HttpResponse::whole(200, Vec::new(), properties.to_string()));
    let http = FakeHttp::with([
        Err(not_found()),
        Err(NetworkFailure::TimedOut),
        Err(NetworkFailure::Failed { code: None }),
        is_there(),
    ]);
    let rig = Rig::new(&[], http).await;
    let detect = || rig.connection.detect_server(OWN);
    for detail in ["ENOTFOUND", "ETIMEDOUT"] {
        let expected = json!({
            "ok": false, "code": "unreachable", "site": "git.example.com/stash", "detail": detail,
        });
        assert_eq!(to_json(detect().await.unwrap()), expected);
    }
    // A failure with no name is a defect, for the caller to report.
    assert!(detect().await.is_err());
    for _ in 0..2 {
        assert_eq!(to_json(detect().await.unwrap())["deployment"], "datacenter");
    }
    assert_eq!(rig.urls().len(), 4);

    let rig = Rig::new(&[], FakeHttp::with([Err(not_found())])).await;
    let target = "https://down.example.com/projects/K/repos/r";
    let error = rig.connection.auth_status(Some(target)).await.unwrap_err();
    assert_eq!(
        error,
        BoardError::refusal("Couldn't reach down.example.com.")
    );
}

/// From `bitbucket-connect.test.ts` and `bitbucket-adapter.test.ts`.
#[tokio::test]
async fn a_failed_network_saves_nothing_and_finds_nothing() {
    let input = json!({ "site": "bitbucket.org", "token": "t", "email": "dana@example.com" });
    let rig = Rig::new(&[], FakeHttp::with([Err(not_found())])).await;
    let result = rig
        .connection
        .connect_token(&serde_json::from_value(input).unwrap())
        .await;
    let expected = json!({ "ok": false, "code": "unreachable", "site": "bitbucket.org", "detail": "ENOTFOUND" });
    assert_eq!(to_json(result.unwrap()), expected);
    assert!(rig.saved().await.is_empty());

    let link = json!({
        "tracker": "bitbucket", "issueId": "7", "displayId": "#7", "repository": "acme/web",
        "url": "https://bitbucket.org/acme/web/pull-requests/7", "pullRequest": true,
    });
    let link = serde_json::from_value(link).unwrap();
    for (failure, is_told) in [
        (not_found(), true),
        (NetworkFailure::TimedOut, true),
        (NetworkFailure::Failed { code: None }, false),
    ] {
        let rig = Rig::new(&[own(ORG)], FakeHttp::with([Err(failure)])).await;
        let found = rig.adapter.get_issue(&link).unwrap().await;
        assert_eq!(found.is_ok(), is_told);
        if let Ok(found) = found {
            assert_eq!(to_json(found), json!({ "status": "unavailable" }));
        }
    }
}

/// From `bitbucket-oauth-tokens.test.ts`, as is the next one.
#[tokio::test]
async fn overlapping_callers_share_one_renewal() {
    let rig = Rig::new(&[oauth()], FakeHttp::answering([renewed()])).await;
    let fresh = || rig.accounts.fresh(credential(&oauth()));
    let (first, second) = tokio::join!(fresh(), fresh());
    assert_eq!(first, second);
    assert_eq!(rig.saved().await, [first.unwrap()]);
    assert_eq!(
        rig.urls(),
        ["https://kangentic.com/oauth/bitbucket/refresh"]
    );
}

/// The token is spent by then, so the pair it bought is all there is.
#[tokio::test]
async fn goes_on_with_a_renewed_pair_that_could_not_be_saved() {
    let rig = Rig::new(&[oauth()], FakeHttp::answering([renewed()])).await;
    rig.outside.store.refuse_next();
    assert!(rig.accounts.fresh(credential(&oauth())).await.is_err());
    assert_eq!(rig.saved().await, [credential(&oauth())]);
    let kept = rig.accounts.fresh(credential(&oauth())).await.unwrap();
    assert_eq!(kept.refresh_token, Some(Secret("refresh-new".to_owned())));
}

/// From `bitbucket-adapter.test.ts`: a failure that is no refusal of Bitbucket's comes out, but last.
#[tokio::test]
async fn tries_every_server_before_it_tells_of_a_failure() {
    let kept = |site: &str| {
        let mut kept = oauth();
        kept["site"] = json!(site);
        kept["savedAt"] = json!("2026-11-01T00:00:00.000Z");
        kept
    };
    let http = FakeHttp::with([Err(not_found())]);
    let (status, tokens) = renewed();
    let answer = HttpResponse::whole(status, Vec::new(), tokens.to_string());
    assert!(http.answer_later().send(Ok(answer)).is_ok());
    let rig = Rig::new(&[kept("https://a.example.com"), kept(ORG)], http).await;
    let failed = rig.adapter.keep_sign_in_alive(None).unwrap().await;
    assert_eq!(failed, Err(BoardError::Network(not_found())));
    let saved = rig.saved().await;
    assert_eq!(saved[0].secret, Secret("access-old".to_owned()));
    assert_eq!(saved[1].secret, Secret("access-new".to_owned()));
}

/// From `bitbucket-connect.test.ts`.
#[tokio::test]
async fn reads_what_the_browser_brings() {
    let opened = |answer: Value| SealedCallback::Opened(Secret(answer.to_string()));
    let whole =
        json!({ "access_token": "access-1", "refresh_token": "refresh-1", "expires_in": 7200 });
    let tokens = BitbucketTokens {
        access_token: Secret("access-1".to_owned()),
        refresh_token: Secret("refresh-1".to_owned()),
        expires_at: "2026-11-17T14:00:00.000Z".to_owned(),
    };
    let declined = SealedCallback::Error {
        code: "access_denied".to_owned(),
        description: None,
    };
    let failed = |text: &str| LoopbackAnswer::Error(text.to_owned());
    for (callback, expected) in [
        (SealedCallback::Ignore, LoopbackAnswer::Ignore),
        (opened(whole), LoopbackAnswer::Done(tokens)),
        (
            opened(json!({ "access_token": "access-1" })),
            failed("Bitbucket's answer had no refresh token."),
        ),
        (
            opened(json!({ "access_token": "a", "refresh_token": "r", "expires_in": 1e300 })),
            LoopbackAnswer::Ignore,
        ),
        (
            SealedCallback::Unopened,
            failed("Kangentic's sign-in service failed."),
        ),
        (declined, failed("Bitbucket sign-in was declined.")),
    ] {
        assert_eq!(answer_of(callback, millisecond(NOW)), expected);
    }

    let rig = Rig::new(&[], FakeHttp::default()).await;
    let options = sign_in_options(rig.accounts.clock.clone(), Arc::new(NoBrowser)).unwrap();
    let page = Url::parse(&(options.build_authorize_url)(50_000).unwrap()).unwrap();
    let state = page
        .query_pairs()
        .find(|(name, _)| name == "state")
        .unwrap()
        .1;
    assert!(!state.is_empty());
    assert_eq!(
        (options.path, options.time_limit.as_secs()),
        ("/bitbucket/callback", 300)
    );
}

/// An image is anybody's, so no server is shown a sign-in for one.
#[tokio::test]
async fn downloads_images_without_a_sign_in() {
    let answers = [(200, json!("one")), (404, json!("")), (200, json!("three"))];
    let rig = Rig::new(&[own(OWN)], FakeHttp::answering(answers)).await;
    let text = format!(
        "![a]({OWN}/a.png) ![b](https://example.com/b.gif) ![c](https://example.com/c.gif)"
    );
    let downloads = rig.adapter.download_images(&text).await.unwrap();
    let types = downloads
        .attachments
        .iter()
        .map(|file| file.media_type.as_str());
    assert_eq!(types.collect::<Vec<_>>(), ["image/png", "image/gif"]);
    assert_eq!(downloads.skipped_count, 1);
    assert_eq!(rig.outside.http.authorizations(), [None, None, None]);
}

#[test]
fn keeps_every_secret_out_of_a_log() {
    let shown = format!("{:?}", credential(&oauth()));
    assert!(
        !shown.contains("access-old") && !shown.contains("refresh-old"),
        "{shown}"
    );
}

/// What the import dialog shows of this board, and what a board that lacks a feature says of it.
#[tokio::test]
async fn says_of_itself_what_the_original_says() {
    let adapter = Rig::new(&[], FakeHttp::default()).await.adapter;
    assert_eq!(
        (adapter.display_name(), adapter.icon()),
        ("Bitbucket", "git-pull-request")
    );
    assert!(!adapter.work_item_type_is_item_type());
    assert!(adapter.download_file_attachments(&[]).is_none());
}

/// "Open the page again" must open the page of this service's waiting sign-in, not another one.
// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn opens_the_waiting_page_again_when_asked() {
    let rig = Rig::new(&[], FakeHttp::default()).await;
    let browser = Arc::new(crate::testing::KeptBrowser::default());
    let (accounts, shown) = (rig.accounts.clone(), browser.clone());
    let connection = BitbucketConnection::new(accounts, LoopbackSignIns::default(), shown);
    let asked_again = async {
        while browser.opened().is_empty() {
            tokio::task::yield_now().await;
        }
        connection.reopen_sign_in().await.unwrap();
        connection.cancel_sign_in();
    };
    let signing_in = async { tokio::join!(connection.sign_in(), asked_again).0 };
    let limit = std::time::Duration::from_secs(30);
    tokio::time::timeout(limit, signing_in)
        .await
        .unwrap()
        .unwrap();
    let opened = browser.opened();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0], opened[1]);
}

/// Any page can call the port a sign-in waits on. What it sends must not end the wait.
#[tokio::test]
async fn takes_no_answer_that_is_not_sealed_for_this_sign_in() {
    use kangentic_boards_shared::shared::loopback_sign_in::CallbackQuery;

    let rig = Rig::new(&[], FakeHttp::default()).await;
    let clock = rig.accounts.clock.clone();
    let options = sign_in_options(clock, Arc::new(NoBrowser)).unwrap();
    let forged = CallbackQuery::from_pairs(&[("state", "wrong"), ("payload", "forged")]);
    assert_eq!((options.handle_callback)(&forged), LoopbackAnswer::Ignore);
}

#[tokio::test]
async fn tells_that_a_server_of_ones_own_cannot_be_reached() {
    let down = FakeHttp::with([Err(NetworkFailure::TimedOut)]);
    let rig = Rig::new(&[], down).await;
    let input = serde_json::from_value(json!({ "site": OWN, "token": "a-token" })).unwrap();
    let told = to_json(rig.connection.connect_token(&input).await.unwrap());
    assert_eq!(
        (&told["ok"], &told["code"]),
        (&json!(false), &json!("unreachable"))
    );
}

#[tokio::test]
async fn saves_nothing_when_what_answers_is_no_bitbucket() {
    let page = HttpResponse::whole(200, Vec::new(), "<html>");
    let rig = Rig::new(&[], FakeHttp::with([Ok(page)])).await;
    let input = serde_json::from_value(json!({
        "site": ORG, "token": "a-token", "email": "dev@example.com",
    }))
    .unwrap();
    let told = to_json(rig.connection.connect_token(&input).await.unwrap());
    assert_eq!(told["code"], "not-bitbucket");
    assert!(rig.saved().await.is_empty());
}

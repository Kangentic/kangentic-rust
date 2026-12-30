//! Compares every request to GitLab, and what comes of it, with the original. Downloads, what is remembered of
//! the saved file and failures of the network are from the original's own tests, because a recording has none of
//! them.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::outside::HttpResponse;
use kangentic_boards_shared::shared::adapter::BoardAdapter;
use kangentic_boards_shared::shared::loopback_sign_in::{
    LoopbackAnswer, LoopbackSignInResult, LoopbackSignIns,
};
use kangentic_boards_shared::shared::reports::ReportLevel;
use kangentic_boards_shared::shared::site_credential_store::{SiteCredential, Sites};
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::Secret;
use serde_json::{Value, json};
use url::Url;

use super::accounts::{GitLabTokens, exchange_code};
use super::adapter::auth_status;
use super::instance::{Instance, find};
use super::oauth::{authorize_url, read_callback, sign_in_options};
use super::*;
use crate::site_accounts::{credential_for_url, host_name_of};
use crate::testing::{
    FakeHttp, NoBrowser, RecordedReports, ServiceRig, already_imported, outcome, to_json,
};

const NOW: &str = "2026-11-17T12:00:00.000Z";
const COM: &str = "https://gitlab.com";
const OWN: &str = "https://git.example.com/gitlab";

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn credential(stored: &Value) -> GitLabCredential {
    GitLabCredential::from_stored(stored).unwrap()
}

struct Rig {
    outside: ServiceRig,
    accounts: GitLabAccounts,
    adapter: GitLabAdapter,
    connection: GitLabConnection,
    reports: Arc<RecordedReports>,
}

impl Rig {
    async fn new(saved: &[Value], http: FakeHttp) -> Self {
        let outside = ServiceRig::at(NOW, http);
        let accounts = gitlab_accounts(&outside.parts());
        for stored in saved {
            accounts.save(credential(stored)).await.unwrap();
        }
        let reports = Arc::new(RecordedReports::default());
        let sign_ins = LoopbackSignIns::default();
        Self {
            adapter: GitLabAdapter::new(accounts.clone()),
            connection: GitLabConnection::new(
                accounts.clone(),
                sign_ins,
                Arc::new(NoBrowser),
                reports.clone(),
            ),
            outside,
            accounts,
            reports,
        }
    }

    async fn saved(&self) -> Vec<GitLabCredential> {
        self.accounts.load().await.into_values().collect()
    }

    fn urls(&self) -> Vec<String> {
        let requests = self.outside.http.requests();
        requests.into_iter().map(|request| request.url).collect()
    }
}

fn tokens_of(tokens: GitLabTokens) -> Value {
    let mut told = json!({
        "accessToken": tokens.access_token, "refreshToken": tokens.refresh_token,
        "expiresAt": tokens.expires_at,
    });
    if let Some(scopes) = tokens.scopes {
        told["scopes"] = json!(scopes);
    }
    told
}

fn signed_in(result: &Value) -> LoopbackSignInResult<GitLabTokens> {
    if result["cancelled"] == true {
        return LoopbackSignInResult::Cancelled;
    }
    if let Some(error) = result["error"].as_str() {
        return LoopbackSignInResult::Failed(error.to_owned());
    }
    let tokens = &result["tokens"];
    let text = |key: &str| tokens[key].as_str().unwrap().to_owned();
    LoopbackSignInResult::Done(GitLabTokens {
        access_token: Secret(text("accessToken")),
        refresh_token: Secret(text("refreshToken")),
        expires_at: text("expiresAt"),
        scopes: serde_json::from_value(tokens["scopes"].clone()).unwrap(),
    })
}

async fn step(rig: &Rig, step: &[Value]) -> Result<Value, BoardError> {
    let first = step.get(1).cloned().unwrap_or_default();
    let second = step.get(2).cloned().unwrap_or_default();
    let given = first.as_str();
    let text = given.unwrap_or_default();
    let (accounts, adapter) = (&rig.accounts, &rig.adapter);
    let now = rig.outside.parts().clock.now_ms();
    let client = async || {
        let saved = accounts.load().await;
        GitLabClient::new(accounts, saved.values().next().unwrap())
    };
    Ok(match step[0].as_str().unwrap() {
        "fetch" => {
            let find = already_imported(HashSet::from(["gitlab.com:101".to_owned()]));
            let input = serde_json::from_value(first).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "check" => to_json(adapter.check_cli(given, None).await?),
        "prepare" => {
            let source = adapter.prepare_source(text, None).unwrap().await?;
            let mut told = json!({
                "label": source.label, "repository": source.repository, "scopeKind": source.scope_kind,
            });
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
            let now = text.parse::<jiff::Timestamp>().unwrap().as_millisecond();
            adapter.keep_sign_in_alive(Some(now)).unwrap().await?;
            Value::Null
        }
        "fresh" => {
            let force = second.as_bool().unwrap();
            to_json(accounts.fresh_at(credential(&first), force, now).await?)
        }
        "scopes" => to_json(with_known_scopes(accounts, credential(&first)).await?),
        "saved" => to_json(rig.saved().await),
        "detect" => to_json(rig.connection.detect_server(text).await?),
        "connect" => {
            let input = serde_json::from_value(first).unwrap();
            to_json(rig.connection.connect_token(&input).await?)
        }
        "sign-in" if second.is_null() => to_json(rig.connection.sign_in(text).await?),
        "sign-in" => to_json(rig.connection.finish(signed_in(&second)).await?),
        "exchange" => {
            let field = |key: &str| first[key].as_str().unwrap();
            let (code, verifier, uri) =
                (field("code"), field("codeVerifier"), field("redirectUri"));
            tokens_of(exchange_code(accounts, code, verifier, uri).await?)
        }
        "paginate" => {
            let query = [("state", "all".to_owned())];
            to_json(client().await.paginate(text, &query).await?)
        }
        "send" => client().await.send(text, &second).await?,
        "text" => to_json(client().await.request_text(text).await?),
        method => panic!("{method}"),
    })
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    for case in ["gitlab-requests", "gitlab-renewals"]
        .into_iter()
        .flat_map(cases)
    {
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
    for case in cases("gitlab-source") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        case.assert_result(&parsed.map(|source| {
            let label = (URL_PARSER.build_label)(&source);
            (source, label)
        }));
    }
    for case in cases("gitlab-authorize-url") {
        let given: Value = case.argument(0);
        let text = |key: &str| given[key].as_str().unwrap();
        case.assert_result(&authorize_url(
            text("redirectUri"),
            text("challenge"),
            text("state"),
        ));
    }
    for case in cases("gitlab-credential-for") {
        let sites = case.argument::<Vec<String>>(0).into_iter();
        let sites: Sites<_> = sites
            .map(|site| (site.clone(), credential(&token(&site))))
            .collect();
        let found = credential_for_url(&sites, &case.argument::<String>(1));
        case.assert_returns(&found.map(|found| found.site.clone()));
    }
    for case in cases("gitlab-host-name") {
        case.assert_returns(&host_name_of(&case.argument::<String>(0)));
    }
    assert_eq!((URL_PARSER.build_label)("no source"), "no source");
}

fn token(site: &str) -> Value {
    json!({ "site": site, "method": "token", "secret": "glpat-1", "account": "dev", "savedAt": NOW })
}

fn oauth() -> Value {
    json!({
        "site": COM, "method": "oauth", "secret": "access-old", "refreshToken": "refresh-old",
        "expiresAt": "2026-11-17T12:01:00.000Z", "account": "dev", "savedAt": NOW, "scopes": ["api"],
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

fn answer(status: u16, body: &Value) -> Result<HttpResponse, NetworkFailure> {
    Ok(HttpResponse::whole(status, Vec::new(), body.to_string()))
}

/// From `gitlab-credential-store-cache.test.ts`, as are the next two.
#[tokio::test]
async fn knows_the_servers_without_reading_the_file() {
    let odd = "https://GitLab.Example.com:8443/team";
    let rig = Rig::new(
        &[token(odd), token(COM), token("not a url")],
        FakeHttp::default(),
    )
    .await;
    let accounts = gitlab_accounts(&rig.outside.parts());
    assert!(accounts.connected_sites().is_empty() && connected_hosts(&accounts).is_empty());
    accounts.warm().await;
    let sites = Vec::from_iter(accounts.connected_sites());
    assert_eq!(sites, [odd, COM, "not a url"]);
    let hosts = Vec::from_iter(connected_hosts(&accounts));
    assert_eq!(hosts, ["gitlab.example.com", "gitlab.com"]);

    let first = accounts.cached().await;
    assert!(Arc::ptr_eq(&first, &accounts.cached().await));
    accounts.save(credential(&token(OWN))).await.unwrap();
    assert!(accounts.connected_sites().contains(OWN) && accounts.connected_sites().contains(COM));
    assert_eq!(accounts.cached().await.len(), 4);
}

#[tokio::test]
async fn a_save_that_fails_adds_no_server() {
    let rig = Rig::new(&[token(COM)], FakeHttp::default()).await;
    let first = rig.accounts.cached().await;
    rig.outside.store.refuse_next();
    assert!(rig.accounts.save(credential(&token(OWN))).await.is_err());
    assert!(!rig.accounts.connected_sites().contains(OWN));
    assert!(!Arc::ptr_eq(&first, &rig.accounts.cached().await));
}

#[tokio::test]
async fn a_server_saved_during_a_read_stays_known() {
    let rig = Rig::new(&[token(COM)], FakeHttp::default()).await;
    let accounts = gitlab_accounts(&rig.outside.parts());
    let read = accounts.cached();
    // The save forgets the read, which then only adds what it found.
    let (_, saved) = tokio::join!(read, accounts.save(credential(&token(OWN))));
    saved.unwrap();
    accounts.cached().await;
    let sites = accounts.connected_sites();
    assert!(sites.contains(OWN) && sites.contains(COM), "{sites:?}");
}

/// GitLab refuses the old sign-in after the user has signed in again. The new one is not lost.
#[tokio::test]
async fn a_sign_in_that_lands_during_a_refused_renewal_stays() {
    let mut reconnected = oauth();
    reconnected["refreshToken"] = json!("refresh-reconnected");
    let rig = Rig::new(&[oauth()], FakeHttp::default()).await;
    let later = rig.outside.http.answer_later();
    let renewal = tokio::spawn({
        let accounts = rig.accounts.clone();
        async move { accounts.fresh(credential(&oauth())).await }
    });
    while rig.urls().is_empty() {
        tokio::task::yield_now().await;
    }
    let saved = rig.accounts.save(credential(&reconnected)).await;
    saved.unwrap();
    later
        .send(answer(400, &json!({ "error": "invalid_grant" })))
        .unwrap_or_else(|_| panic!("the renewal ended"));
    assert!(renewal.await.unwrap().is_err());
    assert_eq!(rig.saved().await, [credential(&reconnected)]);
}

/// From `gitlab-credential-scopes.test.ts`, as is the next one.
#[tokio::test]
async fn asks_again_for_the_scopes_only_after_a_while() {
    let refused = json!({ "message": "401 Unauthorized" });
    for (failure, is_kept) in [
        (answer(401, &refused), true),
        (Err(not_found()), true),
        (Err(NetworkFailure::TimedOut), true),
        // A failure with no name is a defect, for the caller to report.
        (Err(NetworkFailure::Failed { code: None }), false),
    ] {
        let http = FakeHttp::with([failure, answer(200, &json!({ "scopes": ["read_api"] }))]);
        let rig = Rig::new(&[token(COM)], http).await;
        let known = || with_known_scopes(&rig.accounts, credential(&token(COM)));
        assert_eq!(known().await.is_ok(), is_kept);
        if is_kept {
            rig.outside.wait(5 * 60_000 - 1);
            assert_eq!(known().await, Ok(credential(&token(COM))));
            assert_eq!(rig.urls().len(), 1);
            rig.outside.wait(1);
        }
        assert!(known().await.unwrap().is_read_only());
        assert_eq!(rig.urls().len(), 2);
    }
}

#[tokio::test]
async fn callers_share_one_question_about_the_scopes() {
    let http = FakeHttp::answering([(200, json!({ "scopes": ["api"] }))]);
    let rig = Rig::new(&[token(COM)], http).await;
    let writes = rig.outside.files.writes().len();
    let known = || with_known_scopes(&rig.accounts, credential(&token(COM)));
    let (first, second) = tokio::join!(known(), known());
    assert_eq!(first, second);
    assert_eq!(first.unwrap().scopes, Some(vec!["api".to_owned()]));
    assert_eq!(rig.outside.files.writes().len(), writes + 1);
}

#[tokio::test]
async fn finds_nothing_while_the_network_is_down() {
    let link = json!({
        "tracker": "gitlab", "issueId": "4", "displayId": "#4", "repository": "acme/web",
        "url": format!("{COM}/acme/web/-/issues/4"),
    });
    let link = serde_json::from_value(link).unwrap();
    for (failure, is_told) in [
        (not_found(), true),
        (NetworkFailure::TimedOut, true),
        (NetworkFailure::Failed { code: None }, false),
    ] {
        let rig = Rig::new(&[token(COM)], FakeHttp::with([Err(failure.clone())])).await;
        let looked_up = rig.adapter.get_issue(&link).unwrap().await.map(to_json);
        let expected = if is_told {
            Ok(json!({ "status": "unavailable" }))
        } else {
            Err(failure.into())
        };
        assert_eq!(looked_up, expected);
    }
}

/// From `gitlab-instance.test.ts`.
#[tokio::test]
async fn a_server_that_does_not_answer_is_asked_again() {
    let version = answer(401, &json!({ "message": "401 Unauthorized" }));
    let nothing = || answer(404, &json!("Not Found"));
    let http = FakeHttp::with([
        Err(not_found()),
        nothing(),
        Err(NetworkFailure::TimedOut),
        version,
    ]);
    let rig = Rig::new(&[], http).await;
    let origin = "https://example.com";
    let find = || find(&rig.accounts, origin, "gitlab/acme/web");
    assert_eq!(
        find().await,
        Ok(Instance::Unreachable("ENOTFOUND".to_owned()))
    );
    // One that answered and then does not is no GitLab, and no longer path is tried.
    assert_eq!(find().await, Ok(Instance::Other));
    assert_eq!(
        find().await,
        Ok(Instance::GitLab("https://example.com/gitlab".to_owned()))
    );
    let page = |base: &str| format!("https://example.com{base}/api/v4/version");
    assert_eq!(
        rig.urls(),
        [page(""), page(""), page("/gitlab"), page("/gitlab")]
    );

    let rig = Rig::new(&[], FakeHttp::with([Err(not_found())])).await;
    let error = auth_status(&rig.accounts, Some("https://git.example.com/a/b")).await;
    let expected = BoardError::refusal("Couldn't reach git.example.com.");
    assert_eq!(error.unwrap_err(), expected);
}

/// From `gitlab-connect.test.ts`, as are the next four.
#[tokio::test]
async fn a_server_that_cannot_be_reached_is_told_with_its_reason() {
    for (site, failure, detail) in [
        ("git.example.com", not_found(), "ENOTFOUND"),
        ("gitlab.com", not_found(), "ENOTFOUND"),
        ("gitlab.com", NetworkFailure::TimedOut, "ETIMEDOUT"),
    ] {
        let rig = Rig::new(&[], FakeHttp::with([Err(failure)])).await;
        let input = serde_json::from_value(json!({ "site": site, "token": "glpat-x" })).unwrap();
        let result = rig.connection.connect_token(&input).await.unwrap();
        let expected =
            json!({ "ok": false, "code": "unreachable", "site": site, "detail": detail });
        assert_eq!(to_json(result), expected);
        assert!(rig.saved().await.is_empty());
    }
}

#[tokio::test]
async fn connects_without_the_scopes_when_they_cannot_be_read() {
    let input = json!({ "site": "gitlab.com", "token": "glpat-good" });
    let input = serde_json::from_value(input).unwrap();
    let log = kangentic_port_fixtures::Log::listen();
    for (failure, is_reported) in [
        (not_found(), false),
        (NetworkFailure::Failed { code: None }, true),
    ] {
        let http = FakeHttp::with([answer(200, &json!({ "username": "dev" })), Err(failure)]);
        let rig = Rig::new(&[], http).await;
        let result = rig.connection.connect_token(&input).await.unwrap();
        assert_eq!(
            to_json(result),
            json!({ "ok": true, "site": "gitlab.com", "account": "dev" })
        );
        assert_eq!(rig.saved().await[0].scopes, None);
        let reports = rig.reports.taken();
        assert_eq!(reports.len(), usize::from(is_reported));
        for (name, report) in reports {
            assert_eq!((name, report.level), ("TypeError", ReportLevel::Error));
            let tags = report.tags.iter();
            let tags: Vec<_> = tags.map(|(name, value)| (*name, value.as_str())).collect();
            assert_eq!(tags, [("provider", "gitlab"), ("stage", "connect_scopes")]);
        }
    }
    let named = [
        "WARN",
        "[gitlab/connect] token scopes unavailable",
        "error=",
    ];
    log.assert_says(&named, &["glpat-good"]);
}

#[tokio::test]
async fn overlapping_callers_share_one_renewal() {
    let rig = Rig::new(&[oauth()], FakeHttp::answering([renewed()])).await;
    let fresh = || rig.accounts.fresh(credential(&oauth()));
    let (first, second) = tokio::join!(fresh(), fresh());
    assert_eq!(first, second);
    assert_eq!(first.unwrap().secret, Secret("access-new".to_owned()));
    assert_eq!(rig.saved().await[0].secret, Secret("access-new".to_owned()));
    assert_eq!(rig.urls(), ["https://gitlab.com/oauth/token"]);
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

#[tokio::test]
async fn reads_what_the_browser_brings() {
    let read = |query: &'static [(&str, &str)]| {
        let get = |name: &str| {
            query
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        read_callback(get, "s")
    };
    let failed = |text: &str| LoopbackAnswer::Error(text.to_owned());
    for (query, expected) in [
        (&[][..], LoopbackAnswer::Ignore),
        (&[("state", "x"), ("code", "c")], LoopbackAnswer::Ignore),
        (&[("state", "s")], LoopbackAnswer::Ignore),
        (&[("state", "s"), ("code", "")], LoopbackAnswer::Ignore),
        (
            &[("state", "s"), ("code", "c")],
            LoopbackAnswer::Done(Secret("c".to_owned())),
        ),
        (
            &[("state", "s"), ("error", "denied"), ("code", "c")],
            failed("denied"),
        ),
        (
            &[
                ("state", "s"),
                ("error", "denied"),
                ("error_description", ""),
            ],
            failed("denied"),
        ),
        (
            &[
                ("state", "s"),
                ("error", "denied"),
                ("error_description", "No."),
            ],
            failed("No."),
        ),
    ] {
        assert_eq!(read(query), expected, "{query:?}");
    }

    let rig = Rig::new(&[], FakeHttp::answering([renewed()])).await;
    let options = sign_in_options(rig.accounts.clone(), Arc::new(NoBrowser)).unwrap();
    let page = Url::parse(&(options.build_authorize_url)(50_000).unwrap()).unwrap();
    let state = page
        .query_pairs()
        .find(|(name, _)| name == "state")
        .unwrap()
        .1;
    assert_eq!(state.len(), 22);
    assert_eq!(
        (options.path, options.time_limit.as_secs()),
        ("/callback", 300)
    );
    let tokens = (options.finish)(Secret("c".to_owned())).await.unwrap();
    assert_eq!(tokens.access_token, Secret("access-new".to_owned()));
    let sent = rig.outside.http.requests()[0].body.clone().unwrap();
    assert!(
        sent.contains("code=c&redirect_uri=http%3A%2F%2F127.0.0.1%3A50000%2Fcallback&"),
        "{sent}"
    );
}

const UPLOAD: &str = "6c4e4afce4d7683cf08f0434e15444e4";

/// From `gitlab-adapter.test.ts`, as is the next one.
#[tokio::test]
async fn downloads_an_upload_with_the_sign_in_of_its_own_server_only() {
    let answers = [
        (200, json!({ "id": 42 })),
        (200, json!("one")),
        (200, json!("two")),
        (200, json!("three")),
    ];
    let rig = Rig::new(&[token(COM), token(OWN)], FakeHttp::answering(answers)).await;
    let upload = format!("{OWN}/platform/api/uploads/{UPLOAD}/image.png");
    let other = "https://cdn.example.org/shot.png";
    let avatar = format!("{COM}/uploads/-/avatar.png");
    let first = rig
        .adapter
        .download_images(&format!("![image]({upload})"))
        .await
        .unwrap();
    assert_eq!(first.attachments[0].source_url, upload);
    assert_eq!(first.attachments[0].media_type, "image/png");
    let text = format!("![other]({other}) ![avatar]({avatar})");
    let rest = rig.adapter.download_images(&text).await.unwrap();
    assert_eq!((rest.attachments.len(), rest.skipped_count), (2, 0));
    let file = format!("{OWN}/api/v4/projects/42/uploads/{UPLOAD}/image.png");
    let project = format!("{OWN}/api/v4/projects/platform%2Fapi");
    assert_eq!(rig.urls(), [project.as_str(), &file, other, &avatar]);
    let signed = Some("Bearer glpat-1".to_owned());
    assert_eq!(
        rig.outside.http.authorizations(),
        [signed.clone(), signed, None, None]
    );
    let none = rig.adapter.download_images("no images").await.unwrap();
    assert_eq!((none.attachments.len(), none.skipped_count), (0, 0));
}

#[tokio::test]
async fn an_upload_that_cannot_be_had_is_skipped() {
    let text = format!("![image]({COM}/acme/web/uploads/{UPLOAD}/image.png)");
    let missing = || (404, json!({ "message": "404 Not Found" }));
    for answers in [vec![missing()], vec![(200, json!({ "id": 7 })), missing()]] {
        let rig = Rig::new(&[token(COM)], FakeHttp::answering(answers)).await;
        let downloads = rig.adapter.download_images(&text).await.unwrap();
        assert_eq!(
            (downloads.attachments.len(), downloads.skipped_count),
            (0, 1)
        );
        assert_eq!(rig.outside.http.unused_answers(), 0);
    }
    // One renewal for all of them, and none is sent the spent token again.
    let project = json!({ "id": 7 });
    let mut answers = vec![renewed()];
    answers.extend((0..7).map(|_| (200, project.clone())));
    answers.extend((0..7).map(|_| (200, json!("bytes"))));
    let rig = Rig::new(&[oauth()], FakeHttp::answering(answers)).await;
    let image = |number: usize| {
        format!("![shot]({COM}/acme/web/uploads/{UPLOAD}{number}/shot-{number}.png)")
    };
    let text: Vec<_> = (0..7).map(image).collect();
    let downloads = rig.adapter.download_images(&text.join(" ")).await.unwrap();
    assert_eq!(downloads.attachments.len(), 7);
    let renewals = rig
        .urls()
        .into_iter()
        .filter(|url| url.ends_with("/oauth/token"));
    assert_eq!(renewals.count(), 1);
    let authorizations = rig.outside.http.authorizations();
    let signed = authorizations.iter().flatten();
    assert!(
        signed.clone().count() >= 8 && signed.into_iter().all(|sent| sent == "Bearer access-new")
    );
}

/// From `gitlab-credential-store.test.ts`.
#[tokio::test]
async fn reads_every_whole_sign_in_of_the_file() {
    let mut sites =
        json!({ COM: oauth(), OWN: token(OWN), "https://a": "nope", "https://b": null });
    for (site, field, value) in [
        ("https://c", "secret", json!("")),
        ("https://d", "method", json!("password")),
        ("https://e", "site", json!("")),
    ] {
        let mut broken = token(site);
        broken[field] = value;
        sites[site] = broken;
    }
    let rig = Rig::new(&[], FakeHttp::default()).await;
    let vault = rig.outside.parts().vault;
    let text = json!({ "sites": sites }).to_string();
    let encrypted = vault.encrypt(&text).await.unwrap();
    let file = json!({ "encrypted": encrypted }).to_string();
    rig.outside
        .files
        .put("/config/gitlab-credentials.json", &file);
    // Written back as the Electron app wrote it.
    assert_eq!(to_json(rig.saved().await), json!([oauth(), token(OWN)]));
    rig.accounts.save(credential(&token(COM))).await.unwrap();
    assert_eq!(to_json(rig.saved().await), json!([token(COM), token(OWN)]));
    assert_eq!(rig.outside.files.writes(), ["gitlab_credential"]);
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
        ("GitLab", "square-kanban")
    );
    assert!(adapter.work_item_type_is_item_type());
    assert!(adapter.download_file_attachments(&[]).is_none());
}

/// "Open the page again" must open the page of this service's waiting sign-in, not another one.
// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn opens_the_waiting_page_again_when_asked() {
    let rig = Rig::new(&[], FakeHttp::default()).await;
    let browser = Arc::new(crate::testing::KeptBrowser::default());
    let connection = GitLabConnection::new(
        rig.accounts.clone(),
        LoopbackSignIns::default(),
        browser.clone(),
        rig.reports.clone(),
    );
    let asked_again = async {
        while browser.opened().is_empty() {
            tokio::task::yield_now().await;
        }
        connection.reopen_sign_in().await.unwrap();
        connection.cancel_sign_in();
    };
    let signing_in =
        async { tokio::join!(connection.sign_in("https://gitlab.com"), asked_again).0 };
    let limit = std::time::Duration::from_secs(30);
    tokio::time::timeout(limit, signing_in)
        .await
        .unwrap()
        .unwrap();
    let opened = browser.opened();
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[0], opened[1]);
}

/// Any page can call the port a sign-in waits on. A code with another state must not be traded.
#[tokio::test]
async fn takes_no_code_that_is_not_for_this_sign_in() {
    use kangentic_boards_shared::shared::loopback_sign_in::CallbackQuery;

    let rig = Rig::new(&[], FakeHttp::default()).await;
    let options = sign_in_options(rig.accounts.clone(), Arc::new(NoBrowser)).unwrap();
    let forged = CallbackQuery::from_pairs(&[("code", "forged"), ("state", "wrong")]);
    assert_eq!((options.handle_callback)(&forged), LoopbackAnswer::Ignore);
}

#[tokio::test]
async fn the_connection_says_who_is_signed_in() {
    let scopes = FakeHttp::answering([(200, json!({ "scopes": ["api"] }))]);
    let rig = Rig::new(&[token(COM)], scopes).await;
    let project = format!("{COM}/acme/web");
    let asked = rig.connection.auth_status(Some(&project)).await.unwrap();
    assert_eq!(to_json(asked)["connected"], true);
    let nobody = Rig::new(&[], FakeHttp::default()).await;
    let asked = nobody.connection.auth_status(Some(&project)).await.unwrap();
    assert_eq!(to_json(asked)["connected"], false);
}

/// An answer that is no list must not show as a project with no issues.
#[tokio::test]
async fn refuses_issues_that_are_not_a_list() {
    let answers = FakeHttp::answering([
        (200, json!({ "id": 7, "path_with_namespace": "Acme/web" })),
        (200, json!([])),
        (200, json!({})),
    ]);
    let rig = Rig::new(&[token(COM)], answers).await;
    let input = serde_json::from_value(json!({
        "source": "gitlab", "repository": "https://gitlab.com|acme/web", "page": 1, "perPage": 50,
    }))
    .unwrap();
    let find = already_imported(HashSet::new());
    let refused = rig.adapter.fetch(&input, find, None).await;
    let told = refused.err().map(|error| error.to_string());
    assert_eq!(told.as_deref(), Some("the issues are not a list"));
}

/// The sign-in is used without its scopes, and the log says so without the token.
#[tokio::test]
async fn logs_scopes_it_cannot_ask_for_without_the_token() {
    let rig = Rig::new(&[token(COM)], FakeHttp::with([Err(not_found())])).await;
    let log = kangentic_port_fixtures::Log::listen();
    let known = crate::accounts::with_known_scopes(&rig.accounts, credential(&token(COM)));
    assert_eq!(known.await.unwrap().scopes, None);
    let named = ["WARN", "[gitlab/scopes] token scopes unavailable", "error="];
    log.assert_says(&named, &["glpat-1"]);
}

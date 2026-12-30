//! Compares every request to Trello, and what comes of it, with the original. What the original does with a
//! saved sign-in is from its own tests, because its files are Electron's.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{
    FileAttachmentRef, Number, Secret, TrelloConnectInput, TrelloConnectKind,
};
use serde_json::{Value, json};
use url::Url;

use super::api::{API_KEY, authorization, authorize_url, is_authed_download_url};
use super::client::{is_dead_credential_refusal, refused_field};
use super::oauth::{describe_error, sign_in_options, token_in};
use super::*;
use crate::error::{BoardError, NetworkFailure};
use crate::js_date::parse_date;
use crate::outside::HttpResponse;
use crate::seal::seal;
use crate::shared::adapter::{BoardAdapter, FindImported};
use crate::shared::loopback_sign_in::{
    CallbackQuery, LoopbackAnswer, LoopbackSignInResult, LoopbackSignIns,
};
use crate::shared::sealed_token::TRELLO_SEAL_INFO;
use crate::testing::{
    FakeBrowser, FakeHttp, ServiceRig, answers_of, outcome, requests_of, to_json,
};

const NOW: &str = "2026-11-17T12:00:00.000Z";
const FILE: &str = "/config/trello-credentials.json";

struct Rig {
    outside: ServiceRig,
    trello: Arc<TrelloClient>,
}

fn secret(text: &str) -> Secret {
    Secret(text.to_owned())
}

impl Rig {
    async fn new(signed_in: Option<(&str, &str)>, http: FakeHttp) -> Self {
        let outside = ServiceRig::at(parse_date(NOW, &jiff::tz::TimeZone::UTC).unwrap(), http);
        let rig = Self {
            trello: Arc::new(TrelloClient::new(&outside.parts())),
            outside,
        };
        if let Some((api_key, token)) = signed_in {
            rig.save(api_key, token).await;
        }
        rig
    }

    async fn answering(answers: impl IntoIterator<Item = (u16, Value)>) -> Self {
        let answers = answers.into_iter().map(|(status, body)| {
            // Trello refuses in plain text.
            let body = body
                .as_str()
                .map_or_else(|| body.to_string(), str::to_owned);
            HttpResponse::whole(status, Vec::new(), body)
        });
        Self::new(Some(("key-1", "ATTA1")), FakeHttp::answering(answers)).await
    }

    async fn save(&self, api_key: &str, token: &str) {
        let kind = TrelloConnectKind::OwnKey;
        let saved = self
            .trello
            .save_credential(kind, secret(api_key), secret(token));
        saved.await.unwrap();
    }

    fn connection(&self) -> TrelloConnection {
        self.connection_with(Arc::default())
    }

    fn connection_with(&self, browser: Arc<FakeBrowser>) -> TrelloConnection {
        TrelloConnection::new(self.trello.clone(), LoopbackSignIns::default(), browser)
    }

    fn asked(&self) -> usize {
        self.outside.http.requests().len()
    }

    fn authorizations(&self) -> Vec<Option<String>> {
        let requests = self.outside.http.requests().into_iter();
        let of = |headers: Vec<(String, String)>| {
            headers
                .into_iter()
                .find(|(name, _)| name == "Authorization")
                .map(|(_, value)| value)
        };
        requests.map(|request| of(request.headers)).collect()
    }
}

async fn step(rig: &Rig, adapter: &TrelloAdapter, step: &Value) -> Result<Value, BoardError> {
    let text = |index: usize| step[index].as_str().unwrap().to_owned();
    Ok(match step[0].as_str().unwrap() {
        "fetch" => {
            let imported: HashSet<String> = serde_json::from_value(step[2].clone()).unwrap();
            let find: FindImported = Arc::new(move |_, _| Ok(imported.clone()));
            let input = serde_json::from_value(step[1].clone()).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "check" => to_json(adapter.check_cli(None, None).await?),
        "label" => to_json(adapter.resolve_label(&text(1)).unwrap().await?),
        "boards" => to_json(rig.trello.list_boards().await?),
        "validate" => {
            let (api_key, token) = (secret(&text(1)), secret(&text(2)));
            to_json(rig.trello.validate(&api_key, &token).await?)
        }
        method => panic!("{method}"),
    })
}

async fn replay(case: &Case) -> Value {
    let http = answers_of(case.raw_argument(1).unwrap());
    let rig = Rig::new(Some(("key\"1,", "ATTA token")), http).await;
    // Read once, so that the two requests for a board go out in their order.
    rig.trello.credential().await.unwrap();
    let adapter = TrelloAdapter::new(rig.trello.clone());
    let mut outcomes = Vec::new();
    for given in case.raw_argument(0).unwrap().as_array().unwrap() {
        outcomes.push(outcome(step(&rig, &adapter, given).await));
    }
    json!({ "requests": requests_of(&rig.outside.http), "steps": outcomes })
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "trello-requests") {
        case.assert_returns(&replay(&case).await);
    }
}

#[test]
fn reads_small_things_as_the_original_does() {
    let cases = |name: &str| load(env!("CARGO_MANIFEST_DIR"), name);
    for case in cases("trello-refusals") {
        let refusal: String = case.argument(0);
        case.assert_returns(&(
            refused_field(&refusal),
            is_dead_credential_refusal(&refusal),
        ));
    }
    for case in cases("trello-download-url") {
        case.assert_returns(&is_authed_download_url(&case.argument::<String>(0)));
    }
    for case in cases("trello-authorize") {
        let [api_key, token]: [String; 2] = [0, 1].map(|index| case.argument(index));
        let state = case.raw_argument(2).and_then(Value::as_str);
        let url = authorize_url(&api_key, state).unwrap();
        case.assert_returns(&(url, authorization(&Secret(api_key), &Secret(token))));
    }
    for case in cases("trello-credential") {
        let credential = credential::parse(&case.argument::<String>(0)).unwrap();
        let saved = credential.map(|credential| serde_json::to_string(&credential).unwrap());
        case.assert_returns(&json!({ "saved": saved }));
    }
    for case in cases("trello-sealed-token") {
        case.assert_returns(&token_in(&Secret(case.argument(0))).map(|token| token.0));
    }
    for case in cases("trello-sign-in-error") {
        let description: Option<String> = case.argument(1);
        case.assert_returns(&describe_error(case.argument(0), description.as_deref()));
    }
    for case in cases("trello-url") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        case.assert_result(&parsed.map(|board| (URL_PARSER.build_label)(&board)));
    }
}

/// `Only this page's cards are looked up`
#[tokio::test]
async fn looks_up_the_cards_of_the_shown_page_alone() {
    let cards: Value = (0..5)
        .map(|index| json!({ "id": format!("6731f2a0{index:016x}"), "name": "Card" }))
        .collect();
    let rig = Rig::answering([(200, json!([])), (200, cards)]).await;
    rig.trello.credential().await.unwrap();
    let adapter = TrelloAdapter::new(rig.trello.clone());
    let asked = Arc::new(Mutex::new(Vec::new()));
    for page in [1, 2] {
        let heard = Arc::clone(&asked);
        let find: FindImported = Arc::new(move |_, ids: &[String]| {
            heard.lock().unwrap().push(ids.to_vec());
            Ok(HashSet::new())
        });
        let input =
            json!({ "source": "trello", "repository": "AbC123xy", "page": page, "perPage": 2 });
        let input = serde_json::from_value(input).unwrap();
        let shown = adapter.fetch(&input, find, None).await.unwrap();
        let shown: Vec<String> = shown
            .issues
            .into_iter()
            .map(|issue| issue.external_id)
            .collect();
        assert_eq!(shown.len(), 2);
        assert_eq!(asked.lock().unwrap().split_off(0), [shown]);
    }
}

/// The rest is from `trello-client.test.ts`.
#[tokio::test]
async fn pages_from_the_oldest_card_until_nothing_is_new() {
    let card = |index: usize| json!({ "id": format!("6731f2a0{index:016x}") });
    let full: Value = (0..1000).map(|index| card(2000 - index)).collect();
    let rest = json!([card(5), card(4)]);
    let rig = Rig::answering([(200, json!([])), (200, full.clone()), (200, rest)]).await;
    rig.trello.credential().await.unwrap();
    let board = rig.trello.load_board("AbC123xy", true).await.unwrap();
    assert_eq!(board.cards.len(), 1002);
    let last = rig.outside.http.requests().remove(2).url;
    assert!(last.ends_with(&format!("&before={}", card(1001)["id"].as_str().unwrap())));

    let rig = Rig::answering([(200, json!([])), (200, full.clone()), (200, full)]).await;
    rig.trello.credential().await.unwrap();
    let board = rig.trello.load_board("AbC123xy", true).await.unwrap();
    assert_eq!((board.cards.len(), rig.asked()), (1000, 3));
}

#[tokio::test]
async fn a_new_sign_in_is_used_at_once_and_drops_the_boards() {
    let rig = Rig::answering((0..4).map(|_| (200, json!([])))).await;
    rig.trello.load_board("AbC123xy", true).await.unwrap();
    rig.save("key-2", "ATTA2").await;
    let credential = rig.trello.credential().await.unwrap();
    assert_eq!(
        (credential.saved_at.as_str(), credential.token),
        (NOW, secret("ATTA2"))
    );
    rig.trello.load_board("AbC123xy", false).await.unwrap();
    rig.trello.load_board("AbC123xy", false).await.unwrap();
    let old = authorization(&secret("key-1"), &secret("ATTA1"));
    let new = authorization(&secret("key-2"), &secret("ATTA2"));
    let expected = [&old, &old, &new, &new].map(|header| Some(header.clone()));
    assert_eq!(rig.authorizations(), expected);
}

#[tokio::test]
async fn forgets_a_dead_sign_in_and_everything_read_with_it() {
    for refusal in ["invalid token", "invalid key"] {
        let sprint = json!({ "name": "Sprint" });
        let answers = [
            (200, json!([])),
            (200, json!([])),
            (200, sprint),
            (401, json!(refusal)),
        ];
        let rig = Rig::answering(answers).await;
        rig.trello.load_board("AbC123xy", true).await.unwrap();
        rig.trello.board_name("AbC123xy").await.unwrap();
        let error = rig.trello.list_boards().await.unwrap_err();
        assert_eq!(error.to_string(), refusal);
        assert_eq!(rig.outside.files.text(FILE), None);
        assert!(
            rig.trello
                .load_board("AbC123xy", false)
                .await
                .unwrap_err()
                .is_refusal()
        );
        assert!(
            rig.trello
                .board_name("AbC123xy")
                .await
                .unwrap_err()
                .is_refusal()
        );
        assert_eq!(rig.asked(), 4);
    }
}

#[tokio::test]
async fn keeps_a_sign_in_that_is_not_the_refused_one() {
    let rig = Rig::answering([(401, json!("unauthorized permission requested"))]).await;
    assert!(rig.trello.list_boards().await.is_err());
    assert!(rig.trello.credential().await.is_some());

    let (_, asked_with) = rig.trello.credential_and_version().await;
    rig.save("key-2", "ATTA2").await;
    rig.trello.forget_dead_credential(asked_with).await;
    assert_eq!(
        rig.trello.credential().await.unwrap().token,
        secret("ATTA2")
    );
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_encrypted_changes_nothing() {
    let rig = Rig::answering((0..2).map(|_| (200, json!([])))).await;
    rig.trello.load_board("AbC123xy", true).await.unwrap();
    rig.outside
        .store
        .set(|state| state.fail_next_encrypt = true);
    let kind = TrelloConnectKind::OwnKey;
    let saved = rig
        .trello
        .save_credential(kind, secret("key-2"), secret("ATTA2"))
        .await;
    assert!(saved.is_err());
    assert_eq!(
        rig.trello.credential().await.unwrap().token,
        secret("ATTA1")
    );
    rig.trello.load_board("AbC123xy", false).await.unwrap();
    assert_eq!(rig.asked(), 2, "the board is still known");
}

/// However a save and the refusal of the old sign-in fall together, the new one is there at the end.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_never_deletes_the_sign_in_saved_meanwhile() {
    for _ in 0..50 {
        let rig = Rig::answering([]).await;
        let (_, asked_with) = rig.trello.credential_and_version().await;
        let refused = [rig.trello.clone(), rig.trello.clone()].map(|trello| {
            tokio::spawn(async move { trello.forget_dead_credential(asked_with).await })
        });
        rig.save("key-2", "ATTA2").await;
        for refused in refused {
            refused.await.unwrap();
        }
        assert_eq!(
            rig.trello.credential().await.unwrap().token,
            secret("ATTA2")
        );
        assert!(rig.outside.files.text(FILE).is_some());
    }
}

/// As `Promise.all`: the first failure is the answer, and the other read still ends.
#[tokio::test]
async fn a_board_that_fails_leaves_the_other_read_running() {
    let rig = Rig::answering([(404, json!("no board")), (401, json!("invalid token"))]).await;
    rig.trello.credential().await.unwrap();
    let error = rig.trello.load_board("AbC123xy", true).await.unwrap_err();
    assert_eq!(error.service().unwrap().status, 404);
    while rig.outside.files.text(FILE).is_some() {
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.trello.credential().await, None);
}

#[tokio::test]
async fn keeps_trellos_error_when_the_file_cannot_be_deleted() {
    let rig = Rig::answering([(401, json!("invalid token"))]).await;
    rig.outside.files.refuse_writes();
    let log = kangentic_port_fixtures::Log::listen();
    let error = rig.trello.list_boards().await.unwrap_err();
    assert_eq!(error.to_string(), "invalid token");
    let named = ["WARN", "could not delete the dead credential", "error="];
    log.assert_says(&named, &["ATTA1"]);
    assert!(rig.connection().clear_credential().await.is_err());
}

#[tokio::test]
async fn a_failed_connection_is_not_tried_again() {
    let failure = NetworkFailure::Failed { code: None };
    let http = FakeHttp::with([Err(failure.clone())]);
    let rig = Rig::new(Some(("k", "t")), http).await;
    assert_eq!(rig.trello.list_boards().await, Err(failure.into()));
}

#[tokio::test]
async fn shows_the_sign_in_only_to_trellos_own_files() {
    let file = |url: &str| FileAttachmentRef {
        url: url.to_owned(),
        filename: "a.pdf".to_owned(),
        size_bytes: Number::new(10.0),
        external_ref: None,
    };
    let own = "https://trello.com/1/cards/67/attachments/68/download/a.txt";
    let files = [file(own), file("https://example.com/a.txt")];
    let answers = || ["one", "two", "three"].map(|body| (200, json!(body)));
    let rig = Rig::answering(answers()).await;
    let adapter = TrelloAdapter::new(rig.trello.clone());
    let downloads = adapter
        .download_file_attachments(&files)
        .unwrap()
        .await
        .unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (2, 0)
    );
    assert_eq!(downloads.attachments[0].media_type, "application/pdf");
    let text = "![chart](https://images.example.com/chart.png)";
    assert_eq!(
        adapter
            .download_images(text)
            .await
            .unwrap()
            .attachments
            .len(),
        1
    );
    let header = authorization(&secret("key-1"), &secret("ATTA1"));
    assert_eq!(rig.authorizations(), [Some(header), None, None]);

    let answer = HttpResponse::whole(404, Vec::new(), "");
    let rig = Rig::new(None, FakeHttp::answering([answer])).await;
    let adapter = TrelloAdapter::new(rig.trello.clone());
    let downloads = adapter
        .download_file_attachments(&files[..1])
        .unwrap()
        .await
        .unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (0, 1)
    );
    assert_eq!(rig.authorizations(), [None]);
}

#[test]
fn keeps_every_secret_out_of_a_log() {
    let shown = format!(
        "{:?}",
        TrelloCredential {
            kind: TrelloConnectKind::OwnKey,
            api_key: secret("key-1"),
            token: secret("ATTA1"),
            saved_at: String::new(),
        }
    );
    assert!(
        !shown.contains("key-1") && !shown.contains("ATTA1"),
        "{shown}"
    );
}

fn input(kind: &str, api_key: Option<&str>, token: &str) -> TrelloConnectInput {
    serde_json::from_value(json!({ "kind": kind, "apiKey": api_key, "token": token })).unwrap()
}

/// From `trello-ipc-handlers.test.ts`, as are the next ones.
#[tokio::test]
async fn refuses_what_was_not_copied_whole() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    let spaces = "A key or token has no spaces. Copy it again from Trello.";
    for (api_key, token, field, error) in [
        (None, "ATTAtoken", "apiKey", "Paste your API key."),
        (Some("   "), "ATTAtoken", "apiKey", "Paste your API key."),
        (Some("key 1"), "ATTAtoken", "apiKey", spaces),
        (Some("key-1"), "", "token", "Paste the token Trello shows."),
        (Some("key-1"), "ATTA one", "token", spaces),
    ] {
        let answer = rig
            .connection()
            .connect(&input("own-key", api_key, token))
            .await;
        let expected = json!({ "ok": false, "field": field, "error": error });
        assert_eq!(to_json(answer.unwrap()), expected);
    }
}

#[tokio::test]
async fn saves_a_key_and_token_trello_takes() {
    for (kind, used_key) in [("own-key", "key-1"), ("kangentic-key", API_KEY)] {
        let http = FakeHttp::answering([HttpResponse::whole(200, Vec::new(), "[]")]);
        let rig = Rig::new(None, http).await;
        let given = input(kind, Some(" key-1 "), " ATTAtoken ");
        let answer = rig.connection().connect(&given).await.unwrap();
        assert_eq!(to_json(answer), json!({ "ok": true }));
        let header = authorization(&secret(used_key), &secret("ATTAtoken"));
        assert_eq!(rig.authorizations(), [Some(header)]);
        let saved = rig.trello.credential().await.unwrap();
        assert_eq!(
            (saved.api_key, saved.token),
            (secret(used_key), secret("ATTAtoken"))
        );
        let status = to_json(rig.connection().auth_status().await);
        assert_eq!(
            status,
            json!({ "connected": true, "kind": kind, "signInAvailable": true })
        );
        rig.connection().clear_credential().await.unwrap();
        let status = to_json(rig.connection().auth_status().await);
        assert_eq!(
            status,
            json!({ "connected": false, "signInAvailable": true })
        );
    }
}

#[tokio::test]
async fn puts_trellos_refusal_under_the_field_it_blames() {
    for (kind, status, refusal, field) in [
        ("own-key", 401, "invalid key", "apiKey"),
        ("own-key", 401, "invalid token", "token"),
        (
            "own-key",
            500,
            "Trello could not check the token (500): boom",
            "token",
        ),
        ("kangentic-key", 401, "invalid key", "token"),
    ] {
        let body = refusal.rsplit(": ").next().unwrap().to_owned();
        let http = FakeHttp::answering([HttpResponse::whole(status, Vec::new(), body)]);
        let rig = Rig::new(None, http).await;
        let answer = rig
            .connection()
            .connect(&input(kind, Some("key-1"), "ATTA1"))
            .await;
        let expected = json!({ "ok": false, "field": field, "error": refusal });
        assert_eq!(to_json(answer.unwrap()), expected);
        assert_eq!(rig.trello.credential().await, None);
    }
    let failure = NetworkFailure::Failed { code: None };
    let rig = Rig::new(None, FakeHttp::with([Err(failure.clone())])).await;
    let answer = rig
        .connection()
        .connect(&input("own-key", Some("k"), "t"))
        .await;
    assert_eq!(answer, Err(failure.into()));
}

#[tokio::test]
async fn opens_the_page_that_shows_a_token() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    for (kind, given, used_key) in [
        ("own-key", " key-1 ", "key-1"),
        ("kangentic-key", "renderer-key", API_KEY),
    ] {
        let browser = Arc::new(FakeBrowser::default());
        let approval = serde_json::from_value(json!({ "kind": kind, "apiKey": given })).unwrap();
        let connection = rig.connection_with(browser.clone());
        connection.open_approval(&approval).await.unwrap();
        assert_eq!(browser.opened(), [authorize_url(used_key, None).unwrap()]);
    }
    let browser = Arc::new(FakeBrowser::default());
    let connection = rig.connection_with(browser.clone());
    for (given, error) in [
        ("", "Paste your API key."),
        (
            "key 1",
            "A key or token has no spaces. Copy it again from Trello.",
        ),
    ] {
        let approval =
            serde_json::from_value(json!({ "kind": "own-key", "apiKey": given })).unwrap();
        assert_eq!(
            connection.open_approval(&approval).await,
            Err(BoardError::refusal(error))
        );
    }
    assert!(browser.opened().is_empty());
}

#[tokio::test(start_paused = true)]
async fn answers_only_a_refused_sign_in_when_it_lists_boards() {
    let rig = Rig::answering([(401, json!("invalid token"))]).await;
    let listed = rig.connection().list_boards().await.unwrap();
    assert_eq!(
        to_json(listed),
        json!({ "boards": [], "error": "invalid token" })
    );
    let not_connected = rig.connection().list_boards().await.unwrap();
    let error = "Not connected to Trello. Click \"Connect Trello\" to connect.";
    assert_eq!(
        to_json(not_connected),
        json!({ "boards": [], "error": error })
    );
    let checked = TrelloAdapter::new(rig.trello.clone())
        .check_prerequisites(None)
        .await
        .unwrap();
    assert_eq!(
        (checked.cli_ok, checked.auth_ok, checked.message.as_deref()),
        (true, false, Some(error))
    );
    for status in [503, 429] {
        let rig = Rig::answering([
            (status, json!("busy")),
            (status, json!("busy")),
            (status, json!("busy")),
        ])
        .await;
        assert!(rig.connection().list_boards().await.is_err());
    }
}

/// From `trello-oauth.test.ts`. What a browser sign-in has in common is tested where it is.
#[tokio::test]
async fn opens_the_token_the_website_sealed() {
    let http = FakeHttp::answering([
        HttpResponse::whole(200, Vec::new(), "[]"),
        HttpResponse::whole(401, Vec::new(), "invalid token"),
    ]);
    let rig = Rig::new(None, http).await;
    let options = || sign_in_options(rig.trello.clone(), Arc::new(FakeBrowser::default())).unwrap();
    let sign_in = options();
    let page = Url::parse(&(sign_in.build_authorize_url)(50_000).unwrap()).unwrap();
    let sent = |url: &Url, name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .unwrap()
            .1
            .into_owned()
    };
    assert_eq!(sent(&page, "key"), API_KEY);
    let state = sent(&Url::parse(&sent(&page, "return_url")).unwrap(), "state");
    let nonce: Value = serde_json::from_slice(&crate::js::decode_base64(&state)).unwrap();
    let nonce = nonce["nonce"].as_str().unwrap().to_owned();
    let answer = |name: &str, value: &str| {
        (sign_in.handle_callback)(&CallbackQuery::from_pairs(&[
            ("nonce", nonce.as_str()),
            (name, value),
        ]))
    };
    let failed = LoopbackAnswer::Error("Kangentic's sign-in page failed.".to_owned());
    let declined = LoopbackAnswer::Error("Trello sign-in was declined.".to_owned());
    let good = seal(r#"{"token":"ATTAtoken123"}"#, &state, TRELLO_SEAL_INFO);
    let token = secret("ATTAtoken123");
    assert_eq!(
        answer("payload", &good),
        LoopbackAnswer::Done(token.clone())
    );
    let forged = CallbackQuery::from_pairs(&[("nonce", "forged"), ("payload", good.as_str())]);
    assert_eq!((sign_in.handle_callback)(&forged), LoopbackAnswer::Ignore);
    assert_eq!(answer("error", "access_denied"), declined);
    assert_eq!(answer("other", ""), failed);
    for plaintext in ["not json at all", "null", "{}", r#"{"token":"has space"}"#] {
        assert_eq!(
            answer("payload", &seal(plaintext, &state, TRELLO_SEAL_INFO)),
            failed
        );
    }
    let for_jira = seal(
        r#"{"token":"ATTAtoken123"}"#,
        &state,
        "kangentic-jira-oauth-v1",
    );
    assert_eq!(answer("payload", &for_jira), failed);

    assert_eq!((sign_in.finish)(token.clone()).await, Ok(token.clone()));
    let refused = (options().finish)(token).await;
    assert_eq!(
        refused,
        Err(BoardError::SignInFailed("invalid token".to_owned()))
    );
}

#[tokio::test]
async fn saves_a_browser_sign_in_only_when_it_worked() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    let connection = rig.connection();
    let cancelled = connection
        .finish(LoopbackSignInResult::Cancelled)
        .await
        .unwrap();
    assert_eq!(
        to_json(cancelled),
        json!({ "ok": false, "cancelled": true })
    );
    let failed = LoopbackSignInResult::Failed("declined".to_owned());
    let failed = connection.finish(failed).await.unwrap();
    let expected = json!({ "ok": false, "cancelled": false, "error": "declined" });
    assert_eq!(to_json(failed), expected);
    assert_eq!(rig.trello.credential().await, None);
    let done = LoopbackSignInResult::Done(secret("ATTAtoken123"));
    assert_eq!(
        to_json(connection.finish(done).await.unwrap()),
        json!({ "ok": true })
    );
    let saved = rig.trello.credential().await.unwrap();
    assert_eq!(
        (saved.kind, saved.api_key),
        (TrelloConnectKind::KangenticKey, secret(API_KEY))
    );
}

/// "Open the page again" must open the page of this service's waiting sign-in, not another one.
// runs-here: it listens on a port of this computer.
#[tokio::test]
async fn opens_the_waiting_page_again_when_asked() {
    let rig = Rig::new(None, FakeHttp::default()).await;
    let browser = Arc::new(FakeBrowser::default());
    let connection = rig.connection_with(browser.clone());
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

/// A network that is down is not a refusal of the token, so it does not read as one.
#[tokio::test(start_paused = true)]
async fn passes_on_a_network_failure_at_the_end_of_a_sign_in() {
    let down = FakeHttp::with([Err(NetworkFailure::TimedOut)]);
    let rig = Rig::new(None, down).await;
    let options = sign_in_options(rig.trello.clone(), Arc::new(FakeBrowser::default())).unwrap();
    let ended = (options.finish)(secret("ATTA-token")).await;
    assert!(
        ended.is_err() && !matches!(ended, Err(BoardError::SignInFailed(_))),
        "{ended:?}"
    );
}

#[tokio::test]
async fn writes_the_sign_in_again_when_the_secret_store_asks_for_it() {
    let rig = Rig::new(Some(("key-1", "ATTA1")), FakeHttp::default()).await;
    let written = rig.outside.store.encrypted().len();
    rig.outside
        .store
        .set(|state| state.should_re_encrypt = true);
    assert!(rig.trello.credential().await.is_some());
    assert_eq!(rig.outside.store.encrypted().len(), written + 1);
}

#[tokio::test]
async fn lists_no_board_without_an_error_when_the_account_has_none() {
    let rig = Rig::answering([(200, json!([]))]).await;
    let listed = rig.connection().list_boards().await.unwrap();
    assert_eq!(to_json(listed), json!({ "boards": [] }));
}

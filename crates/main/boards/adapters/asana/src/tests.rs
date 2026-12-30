//! Compares every request to Asana, and what comes of it, with the original. Downloads and the saved token
//! are from the original's own tests, because a recording has neither.

use std::collections::HashSet;

use kangentic_boards_shared::error::{BoardError, NetworkFailure};
use kangentic_boards_shared::shared::adapter::BoardAdapter;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{AsanaSetPatInput, FileAttachmentRef, Number, Secret};
use serde_json::{Value, json};

use super::client::{is_authed_download_host, parse_credential};
use super::*;
use crate::testing::{FakeHttp, FakeSecretStore, ServiceRig, already_imported, outcome, to_json};

const NOW: &str = "2026-11-17T12:00:00.000Z";
const FILE: &str = "/config/asana-credentials.json";
const TOKEN: &str = "1/12345:abcdefghijklmnopqrstuvwxyz";

async fn rig(token: Option<&str>, http: FakeHttp) -> (ServiceRig, AsanaAdapter) {
    let outside = ServiceRig::at(NOW, http);
    let client = AsanaClient::new(&outside.parts());
    if let Some(token) = token {
        let saved = client.account.save(Secret(token.to_owned()), String::new());
        saved.await.unwrap();
        // Read once, so that requests that go out together keep their order.
        client.credential().await.unwrap();
    }
    (outside, AsanaAdapter::new(client))
}

async fn step(adapter: &AsanaAdapter, step: &Value) -> Result<Value, BoardError> {
    let text = |index: usize| step[index].as_str().unwrap().to_owned();
    Ok(match step[0].as_str().unwrap() {
        "fetch" => {
            let imported: HashSet<String> = serde_json::from_value(step[2].clone()).unwrap();
            let find = already_imported(imported);
            let input = serde_json::from_value(step[1].clone()).unwrap();
            to_json(adapter.fetch(&input, find, None).await?)
        }
        "check" => to_json(adapter.check_cli(None, None).await?),
        "label" => to_json(adapter.resolve_label(&text(1)).unwrap().await?),
        "validate" => {
            let user = adapter.asana.account.validate(&Secret(text(1))).await?;
            let email = crate::answer::nested(&user, "data", "email")?;
            json!(email.as_str().unwrap_or_default())
        }
        method => panic!("{method}"),
    })
}

async fn replay(case: &Case) -> Value {
    let http = FakeHttp::recorded(case.raw_argument(1).unwrap());
    let (outside, adapter) = rig(Some("1/12345:token"), http).await;
    let mut outcomes = Vec::new();
    for given in case.raw_argument(0).unwrap().as_array().unwrap() {
        outcomes.push(outcome(step(&adapter, given).await));
    }
    json!({ "requests": outside.http.written(), "steps": outcomes })
}

#[tokio::test(start_paused = true)]
async fn asks_and_answers_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "asana-requests") {
        case.assert_returns(&replay(&case).await);
    }
}

#[test]
fn reads_small_things_as_the_original_does() {
    let cases = |name: &str| load(env!("CARGO_MANIFEST_DIR"), name);
    for case in cases("asana-credential") {
        let credential = parse_credential(&case.argument::<String>(0)).unwrap();
        let (token, email) = credential
            .map(|credential| (credential.access_token, credential.user_email))
            .unzip();
        case.assert_returns(&(token, email.filter(|email| !email.is_empty())));
    }
    for case in cases("asana-download-host") {
        case.assert_returns(&is_authed_download_host(&case.argument::<String>(0)));
    }
    for case in cases("asana-url") {
        let parsed = (URL_PARSER.parse)(&case.argument::<String>(0));
        case.assert_result(&parsed.map(|project| (URL_PARSER.build_label)(&project)));
    }
}

fn file(url: &str, filename: &str, external_ref: Option<&str>) -> FileAttachmentRef {
    FileAttachmentRef {
        url: url.to_owned(),
        filename: filename.to_owned(),
        size_bytes: Number::ZERO,
        external_ref: external_ref.map(str::to_owned),
    }
}

#[tokio::test]
async fn shows_the_token_only_to_asanas_own_places() {
    let files = [
        (
            "https://app.asana.com/api/1.0/attachments/123/download",
            true,
        ),
        (
            "https://asana-user-private-us-east-1.s3.amazonaws.com/abc?X-Amz-...",
            false,
        ),
        ("http://app.asana.com/x", false),
        ("https://app.asana.com:443/x", true),
        ("https://app.asana.com:8443/x", false),
        ("https://app.asana.com.evil.com/x", false),
        ("https://cdn.example.com/some-image.png", false),
    ];
    let given: Vec<_> = files
        .iter()
        .map(|(url, _)| file(url, "doc.PDF", None))
        .collect();
    let answers = || files.iter().map(|_| (200, json!("bytes")));
    for token in [Some(TOKEN), None] {
        let (outside, adapter) = rig(token, FakeHttp::answering(answers())).await;
        let downloads = adapter
            .download_file_attachments(&given)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(downloads.attachments.len(), files.len());
        assert_eq!(downloads.attachments[0].media_type, "application/pdf");
        let expected: Vec<_> = files
            .iter()
            .map(|(_, is_shown)| {
                token
                    .filter(|_| *is_shown)
                    .map(|token| format!("Bearer {token}"))
            })
            .collect();
        assert_eq!(outside.http.authorizations(), expected);
    }
    let (outside, adapter) = rig(Some(TOKEN), FakeHttp::default()).await;
    let broken = [file("not a url at all", "broken.png", None)];
    let downloads = adapter
        .download_file_attachments(&broken)
        .unwrap()
        .await
        .unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (0, 1)
    );
    assert!(outside.http.requests().is_empty());

    let answers = [(200, json!("bytes")), (404, json!("gone"))];
    let (_, adapter) = rig(Some(TOKEN), FakeHttp::answering(answers)).await;
    let text = "![a](https://app.asana.com/a.png) ![b](https://app.asana.com/b.png)";
    let downloads = adapter.download_images(text).await.unwrap();
    assert_eq!(
        (downloads.attachments.len(), downloads.skipped_count),
        (1, 1)
    );
}

/// From `asana-attachments.test.ts`.
#[tokio::test(start_paused = true)]
async fn asks_for_a_new_address_right_before_it_downloads() {
    let old = "https://app.asana.com/api/1.0/attachments/999/ORIGINAL";
    let fresh = "https://app.asana.com/api/1.0/attachments/999/FRESH";
    let log = kangentic_port_fixtures::Log::listen();
    for (answer, expected) in [
        (
            vec![(
                200,
                json!({ "data": { "gid": "999", "download_url": fresh } }),
            )],
            fresh,
        ),
        (vec![(200, json!({ "data": { "gid": "999" } }))], old),
        (vec![(500, json!("Internal Server Error")); 3], old),
    ] {
        let asked = answer.len();
        let answers = answer.into_iter().chain([(200, json!("bytes"))]);
        let (outside, adapter) = rig(Some(TOKEN), FakeHttp::answering(answers)).await;
        let files = [file(old, "photo.png", Some("999"))];
        let downloads = adapter
            .download_file_attachments(&files)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(
            (downloads.attachments.len(), downloads.skipped_count),
            (1, 0)
        );
        let requests = outside.http.requests();
        assert_eq!(
            requests[0].url,
            "https://app.asana.com/api/1.0/attachments/999?opt_fields=name%2Csize%2Cdownload_url%2Cresource_subtype"
        );
        assert_eq!(requests[asked].url, expected);
    }
    let named = [
        "WARN",
        "[asana/client] failed to fetch an attachment",
        "error=",
    ];
    log.assert_says(&named, &[TOKEN, fresh]);
}

#[tokio::test]
async fn a_refused_token_is_deleted() {
    let (outside, adapter) = rig(Some(TOKEN), FakeHttp::answering([(401, json!("revoked"))])).await;
    let checked = adapter.check_prerequisites(None).await.unwrap();
    let error = "Asana authentication failed. Re-paste your Personal Access Token. (revoked)";
    assert_eq!(checked.message.as_deref(), Some(error));
    assert_eq!(outside.files.text(FILE), None);
    let checked = adapter.check_prerequisites(None).await.unwrap();
    let error = "Not connected to Asana. Click \"Connect Asana\" to paste a Personal Access Token.";
    assert_eq!(
        (checked.cli_ok, checked.auth_ok, checked.message.as_deref()),
        (true, false, Some(error))
    );
}

#[tokio::test]
async fn a_token_that_cannot_be_deleted_is_kept() {
    let answers = [(401, json!("revoked")), (200, json!({ "data": {} }))];
    let (outside, adapter) = rig(Some(TOKEN), FakeHttp::answering(answers)).await;
    outside.files.keep_files();
    let checked = adapter.check_prerequisites(None).await.unwrap();
    assert!(!checked.message.unwrap().contains("Asana"));
    assert!(adapter.check_prerequisites(None).await.unwrap().auth_ok);
}

fn pasted(token: &str) -> AsanaSetPatInput {
    AsanaSetPatInput {
        token: Secret(token.to_owned()),
    }
}

/// A bug of the original, kept: its dialog has a client of its own, so the imports do not hear of a new
/// token or a Disconnect.
#[tokio::test]
async fn the_imports_keep_the_token_they_read() {
    let user = json!({ "data": { "email": "dana@example.com" } });
    let answers = [
        (200, user.clone()),
        (200, user.clone()),
        (200, user.clone()),
        (401, json!("")),
        (200, user),
    ];
    let (outside, adapter) = rig(Some(TOKEN), FakeHttp::answering(answers)).await;
    let connection = AsanaConnection::new(&adapter.asana);
    let newer = "2/67890:abcdefghijklmnopqrstuvwxyz";
    assert!(connection.set_token(&pasted(newer)).await.ok);
    adapter.check_prerequisites(None).await.unwrap();
    connection.clear_credential().await.unwrap();
    assert!(!connection.auth_status().await.connected);
    adapter.check_prerequisites(None).await.unwrap();
    // Its refusal ends that. It deletes whatever is saved by then.
    adapter.check_prerequisites(None).await.unwrap();
    assert!(connection.set_token(&pasted(newer)).await.ok);
    let shown = outside.http.authorizations();
    let expected = [newer, TOKEN, TOKEN, TOKEN, newer].map(|token| Some(format!("Bearer {token}")));
    assert_eq!(shown, expected);
    assert_eq!(
        adapter.asana.credential().await.unwrap().access_token.0,
        newer
    );
}

#[tokio::test]
async fn saves_a_token_asana_takes() {
    let answers = [
        (200, json!({ "data": { "email": "dana@example.com" } })),
        (200, json!({ "data": {} })),
        (401, json!("no")),
        (200, json!({})),
        (200, json!(null)),
    ];
    let (outside, adapter) = rig(None, FakeHttp::answering(answers)).await;
    let connection = AsanaConnection::new(&adapter.asana);
    assert_eq!(
        to_json(connection.auth_status().await),
        json!({ "connected": false })
    );
    let connect = async |token: &str| to_json(connection.set_token(&pasted(token)).await);
    let refused = |error: &str| json!({ "ok": false, "error": error });
    let shape = "That does not look like an Asana Personal Access Token. Copy the full token from app.asana.com/0/my-apps.";
    assert_eq!(
        connect(" \n").await,
        refused("Personal Access Token cannot be empty.")
    );
    assert_eq!(connect(&"x".repeat(29)).await, refused(shape));
    assert_eq!(connect(&format!("{TOKEN} {TOKEN}")).await, refused(shape));
    let email = "dana@example.com";
    assert_eq!(
        connect(&format!(" {TOKEN}\n")).await,
        json!({ "ok": true, "email": email })
    );
    assert_eq!(
        to_json(connection.auth_status().await),
        json!({ "connected": true, "email": email })
    );
    assert_eq!(outside.files.writes(), ["asana_credential"]);
    // 30 is long enough.
    assert_eq!(connect(&"x".repeat(30)).await, json!({ "ok": true }));
    assert_eq!(
        to_json(connection.auth_status().await),
        json!({ "connected": true })
    );
    assert_eq!(
        connect(TOKEN).await,
        refused("Asana token validation failed (401): no")
    );
    // The original shows the engine's own texts too.
    let undefined = "Cannot read properties of undefined (reading 'email')";
    assert_eq!(connect(TOKEN).await, refused(undefined));
    let null = "Cannot read properties of null (reading 'data')";
    assert_eq!(connect(TOKEN).await, refused(null));
    connection.clear_credential().await.unwrap();
    connection.clear_credential().await.unwrap();

    let failure = NetworkFailure::Failed { code: None };
    let (_, adapter) = rig(None, FakeHttp::with([Err(failure)])).await;
    let answer = AsanaConnection::new(&adapter.asana)
        .set_token(&pasted(TOKEN))
        .await;
    assert_eq!(to_json(answer), refused("fetch failed"));
}

/// From `asana-credential-store.test.ts`. The rest of it is tested with the encrypted file.
#[tokio::test]
async fn encrypts_an_old_token_again_when_it_reads_it() {
    let store = FakeSecretStore {
        re_encrypts: true,
        ..FakeSecretStore::default()
    };
    let outside = ServiceRig::with_store(NOW, FakeHttp::default(), store);
    let client = AsanaClient::new(&outside.parts());
    client
        .account
        .save(Secret(TOKEN.to_owned()), String::new())
        .await
        .unwrap();
    assert_eq!(client.credential().await.unwrap().access_token.0, TOKEN);
    assert_eq!(outside.files.writes().len(), 2);

    outside.files.put(FILE, "not-valid-json");
    assert_eq!(client.account.load().await, None);
    outside.files.put(FILE, r#"{"someOtherKey":"value"}"#);
    assert_eq!(client.account.load().await, None);
}

#[test]
fn keeps_the_token_out_of_a_log() {
    let saved = json!({ "accessToken": TOKEN }).to_string();
    let shown = format!("{:?}", parse_credential(&saved).unwrap().unwrap());
    assert!(!shown.contains(TOKEN), "{shown}");
}

/// What the import dialog shows of this board, and what a board that lacks a feature says of it.
#[tokio::test]
async fn says_of_itself_what_the_original_says() {
    let (_outside, adapter) = rig(None, FakeHttp::default()).await;
    assert_eq!(
        (adapter.display_name(), adapter.icon()),
        ("Asana", "kanban-square")
    );
    assert!(!adapter.work_item_type_is_item_type());
    let link = kangentic_shared_domain::issue_links::ParsedIssueLink {
        tracker: kangentic_shared_types::IssueTracker::Github,
        issue_id: "1".to_owned(),
        display_id: "#1".to_owned(),
        repository: None,
        url: "https://example.com/1".to_owned(),
        pull_request: false,
    };
    assert!(adapter.get_issue(&link).is_none());
    assert!(adapter.keep_sign_in_alive(None).is_none());
}

/// The import goes on without the files of that task, and the log says which step failed.
#[tokio::test]
async fn a_task_whose_files_cannot_be_listed_has_none() {
    let answers = [(404, json!("gone"))];
    let (_, adapter) = rig(Some(TOKEN), FakeHttp::answering(answers)).await;
    let log = kangentic_port_fixtures::Log::listen();
    let tasks = [json!({ "gid": "7", "num_attachments": 1 })];
    let files = adapter.asana.attachments_of(&tasks).await.unwrap();
    assert!(files["7"].is_empty());
    let named = [
        "WARN",
        "[asana/client] failed to list the attachments of a task",
        "error=",
    ];
    log.assert_says(&named, &[TOKEN]);
}

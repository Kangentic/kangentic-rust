use super::*;
use kangentic_port_fixtures::load;
use serde_json::json;
use std::collections::BTreeMap;
use std::future::ready;

use crate::disk::MemoryDisk;

fn no_download() -> Download {
    Arc::new(|_, _| panic!("nothing is fetched yet"))
}

#[test]
fn reads_what_the_manifest_lists() {
    for (fixture, platform) in [
        ("newer/host-assets-win32", Platform::Windows),
        ("newer/host-assets-linux", Platform::Linux),
    ] {
        for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
            let disk = Arc::new(MemoryDisk::new(case.files()));
            let programs = HostPrograms::new(disk, platform, case.argument(3), no_download());
            let found = programs.read(&case.argument::<String>(0), &case.argument::<String>(1));
            let shown = |asset: &HostAsset| {
                json!({
                    "version": asset.version, "sha256": asset.sha256,
                    "arch": if asset.arch == HostArch::X64 { "x64" } else { "arm64" },
                    "filePath": asset.file_path, "prepares": asset.prepare.is_some(),
                })
            };
            let assets: Vec<_> = found.assets.iter().map(shown).collect();
            let (kind, problem) = found.problem.unzip();
            case.assert_returns(&json!({
                "assets": assets, "problem": problem,
                "problemKind": kind.map(HostProgramProblem::as_str),
            }));
        }
    }
}

#[test]
fn a_manifest_that_is_no_json_is_a_problem() {
    let files = BTreeMap::from([(
        "/app/host/manifest.json".to_owned(),
        "{ not json".to_owned(),
    )]);
    let programs = HostPrograms::new(
        Arc::new(MemoryDisk::new(&files)),
        Platform::Linux,
        None,
        no_download(),
    );
    let found = programs.read("/app/host", "1.0.0");
    assert!(found.assets.is_empty());
    let (kind, problem) = found.problem.unwrap();
    assert_eq!(kind, HostProgramProblem::ManifestUnreadable);
    assert!(problem.starts_with("The host program's manifest could not be read: "));
}

// From `tests/unit/host-assets.test.ts`, because the recorder has no open files.

const ARCHIVE: &str = "pretend this is a 45 MB tarball";
const URL: &str = "https://example.test/releases/v0.52.0/host.tar.gz";
const DESTINATION: &str = "/cache/0.52.0/host.tar.gz";

/// What a server says: a status and a body, or that it cannot be reached.
type Answers = Vec<std::result::Result<(u16, &'static str), &'static str>>;

struct Network {
    disk: Arc<MemoryDisk>,
    programs: HostPrograms,
    asked: Arc<Mutex<Vec<String>>>,
}

fn network(files: &[(&str, &str)], answers: Answers) -> Network {
    let files = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    let disk = Arc::new(MemoryDisk::new(&files));
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let calls = asked.clone();
    let download: Download = Arc::new(move |url, time_limit| {
        assert_eq!(time_limit, Duration::from_secs(600));
        let answer = {
            let mut calls = lock(&calls);
            calls.push(url.to_owned());
            answers[(calls.len() - 1).min(answers.len() - 1)]
        };
        Box::pin(async move {
            tokio::task::yield_now().await;
            let (status, body) =
                answer.map_err(|message| HostError::named("TypeError", message))?;
            let body: Later<Result<Vec<u8>>> = Box::pin(ready(Ok(body.as_bytes().to_vec())));
            Ok(DownloadAnswer { status, body })
        })
    });
    let programs = HostPrograms::new(
        disk.clone(),
        Platform::Linux,
        Some("/cache".to_owned()),
        download,
    );
    Network {
        disk,
        programs,
        asked,
    }
}

fn options() -> DownloadOptions {
    DownloadOptions {
        url: URL.to_owned(),
        destination: DESTINATION.to_owned(),
        sha256: hex(&Sha256::digest(ARCHIVE)),
        expected_size: Some(ARCHIVE.len() as f64),
    }
}

fn only_the_archive() -> BTreeMap<String, String> {
    BTreeMap::from([(DESTINATION.to_owned(), ARCHIVE.to_owned())])
}

#[tokio::test]
async fn keeps_a_download_that_is_right_and_fetches_it_once() {
    // The second has an older copy in its way.
    for files in [
        &[][..],
        &[(DESTINATION, "a truncated or tampered file")][..],
    ] {
        let network = network(files, vec![Ok((200, ARCHIVE))]);
        let both = [
            network.programs.download_verified(options()),
            network.programs.download_verified(options()),
        ];
        for download in both {
            assert_eq!(download.await, Ok(()));
        }
        assert_eq!(network.programs.download_verified(options()).await, Ok(()));
        assert_eq!(network.disk.left(), only_the_archive());
        assert_eq!(
            network.disk.mode_of(&format!("{DESTINATION}.part")),
            Some(0o600)
        );
        assert_eq!(*lock(&network.asked), [URL]);
    }
}

#[tokio::test]
async fn a_failed_download_is_tried_again_when_asked() {
    let network = network(&[], vec![Ok((503, "")), Ok((200, ARCHIVE))]);
    let error = network
        .programs
        .download_verified(options())
        .await
        .unwrap_err();
    assert_eq!(
        error.message(),
        "Could not download the host program: example.test answered 503."
    );
    assert!(error.is_refusal());
    assert_eq!(network.programs.download_verified(options()).await, Ok(()));
    assert_eq!(network.disk.left(), only_the_archive());
}

#[tokio::test]
async fn keeps_nothing_that_is_not_the_program() {
    let cases = [
        (
            Ok((200, "pretend this is a 45 MB tarbalL")),
            HOST_PROGRAM_MISMATCH_ERROR_NAME,
            "The host program downloaded does not match the checksum this build of Kangentic carries, so it was not kept or sent to the host.",
        ),
        (
            Ok((200, "short")),
            HOST_PROGRAM_MISMATCH_ERROR_NAME,
            "The host program downloaded is 5 bytes and its manifest says 31, so it was not kept.",
        ),
        (
            Err("fetch failed"),
            "Error",
            "Could not download the host program from example.test: fetch failed",
        ),
    ];
    for (answer, name, message) in cases {
        let network = network(&[], vec![answer]);
        let error = network
            .programs
            .download_verified(options())
            .await
            .unwrap_err();
        assert_eq!(
            (error.name(), error.message(), error.is_refusal()),
            (name, message, false)
        );
        assert_eq!(error.error.cause.is_some(), answer.is_err());
        assert!(network.disk.left().is_empty());
    }
}

#[tokio::test]
async fn an_asset_that_is_not_here_downloads_itself() {
    let sha256 = hex(&Sha256::digest(ARCHIVE));
    let manifest = json!({ "version": "0.52.0", "assets": [{ "arch": "x64", "file": "host.tar.gz", "sha256": sha256, "size": 31, "url": URL }] });
    let network = network(
        &[("/app/host/manifest.json", &manifest.to_string())],
        vec![Ok((200, ARCHIVE))],
    );
    let found = network.programs.read("/app/host", "0.52.0");
    assert!(lock(&network.asked).is_empty());
    let prepare = found.assets[0].prepare.clone().unwrap();
    assert_eq!(prepare().await, Ok(()));
    assert_eq!(network.disk.left()[DESTINATION], ARCHIVE);
}

/// A file that cannot be opened is not the same as one that is not there.
#[test]
fn a_manifest_that_cannot_be_opened_is_a_problem() {
    let manifest = "/app/host/manifest.json";
    let files = BTreeMap::from([(manifest.to_owned(), "{}".to_owned())]);
    let disk = Arc::new(MemoryDisk::new(&files));
    disk.refuse("read", manifest);
    let programs = HostPrograms::new(disk, Platform::Linux, None, no_download());
    let found = programs.read("/app/host", "1.0.0");
    assert!(found.assets.is_empty());
    let (kind, problem) = found.problem.unwrap();
    assert_eq!(kind, HostProgramProblem::ManifestUnreadable);
    assert!(
        problem.starts_with("The host program's manifest could not be read: "),
        "{problem}"
    );
}

//! The pictures an agent gets of an artifact, from the parts the app has. No page is drawn: the browser turns
//! each one down. The artifact server listens on 127.0.0.1, and only these tests connect.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use kangentic_agent_common::Platform;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_app_traits::PartError;
use kangentic_artifacts::actions::{ArtifactActions, ArtifactScope, OneOffFiles};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::ArtifactFileHash;
use kangentic_artifacts::files::local::LocalDisk;
use kangentic_artifacts::outside::Machine;
use kangentic_artifacts::page::live_page::{StillPages, StillWork};
use kangentic_artifacts::pictures::picture::{
    DecodedPicture, PictureError, PictureJob, PictureThreads, PictureWork, RgbaPicture, Stop,
};
use kangentic_artifacts::pictures::picture_size::PictureSize;
use kangentic_artifacts::pictures::{
    ArtifactPictures, CaptureOrder, DrawError, LabeledFrame, PicturePngs, PicturePurpose,
};
use kangentic_artifacts::server::request::Served;
use kangentic_artifacts::server::site::{ServedArtifact, ViewerFolder};
use kangentic_artifacts::server::{ArtifactServers, artifact_server_key};
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_types::{LocalArtifact, Number, ViewerVersionRef};
use serde_json::json;

use super::super::TestStamps;
use super::super::disk::Disk;
use super::{FixedClock, NoLocks, NoReports};
use crate::app::{Pictures, Shot, ViewerPictures};

/// Turns every page down, and keeps the addresses it was asked for.
#[derive(Default)]
struct NoPage(Mutex<Vec<String>>);

#[async_trait]
impl StillPages for NoPage {
    async fn with_still_page(&self, url: &str, _: PictureSize, _: StillWork<'_>) -> Result<()> {
        self.0.lock().unwrap().push(url.to_owned());
        Err(PartError::Failed(Caught::named(
            "Error",
            "The page did not load",
        )))
    }
}

/// A picture thread that fails, so the PNG is made without it.
struct NoThread;

impl PictureWork for NoThread {
    fn run(&self, _: PictureJob, _: &Stop) -> std::result::Result<DecodedPicture, PictureError> {
        Err(PictureError::Encoding("no thread".to_owned()))
    }
}

struct NoFiles;

#[async_trait]
impl OneOffFiles for NoFiles {
    async fn read(&self, _: &str) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

fn viewer() -> (ViewerPictures, Arc<NoPage>) {
    let platform = Platform::Windows;
    let reports: Arc<dyn ErrorReports> = Arc::new(NoReports);
    let machine = Machine {
        clock: Arc::new(FixedClock),
        random: Arc::new(TestStamps::default()),
    };
    let disk = Disk::new(BTreeMap::new(), None, None);
    let hosts = ProjectHosts {
        platform,
        remote_of_project: Arc::new(|_| Ok(None)),
        access: Arc::new(|_| None),
    };
    let local = LocalDisk {
        disk: Arc::new(disk.clone()),
        patient: Arc::new(disk.clone()),
        platform,
        machine: machine.clone(),
    };
    let folder = ViewerFolder {
        root: None,
        platform,
        files: Arc::new(disk),
    };
    let actions = Arc::new(ArtifactActions {
        artifacts: LocalArtifacts::new(hosts, local, reports.clone()),
        servers: Arc::new(ArtifactServers::new(
            folder,
            machine.clone(),
            reports.clone(),
        )),
        locks: Arc::new(NoLocks),
        machine,
    });
    let pages = Arc::new(NoPage::default());
    let pictures = ArtifactPictures::new(
        pages.clone(),
        Arc::new(CaptureOrder::default()),
        reports.clone(),
    );
    let threads = PictureThreads::new(
        Arc::new(NoThread),
        Duration::from_secs(30),
        Duration::from_secs(30),
    );
    let viewer = ViewerPictures {
        actions,
        pictures: Arc::new(pictures),
        pngs: Arc::new(PicturePngs::new(Arc::new(threads), reports)),
    };
    (viewer, pages)
}

fn picture(width: u32, height: u32) -> Arc<RgbaPicture> {
    let pixels = usize::try_from(width * height * 4).unwrap();
    Arc::new(RgbaPicture {
        width,
        height,
        rgba: vec![255; pixels],
    })
}

fn second_board() -> Shot<'static> {
    Shot {
        board: 1,
        target: None,
        steps: None,
    }
}

// runs-here: it listens on 127.0.0.1 and nothing connects.
#[tokio::test]
async fn a_saved_picture_is_taken_of_the_version_and_board_that_were_asked_for() {
    let (viewer, pages) = viewer();
    let artifact: LocalArtifact = serde_json::from_value(json!({
        "id": "aaaaaaaaaaaa", "taskId": "task-1", "name": "Pricing", "kind": "canvas", "original": null,
        "versions": [{ "number": 1, "savedAt": "2026-12-10T10:00:01.000Z", "bytes": 10 },
            { "number": 2, "savedAt": "2026-12-10T10:00:02.000Z", "bytes": 10 }],
        "nextVersion": 3, "createdAt": "2026-12-10T10:00:00.000Z", "updatedAt": "2026-12-10T10:00:00.000Z",
    }))
    .unwrap();
    let scope = ArtifactScope {
        project_id: "a".to_owned(),
        task_id: "task-1".to_owned(),
        place: viewer.actions.artifacts.place("/a").unwrap(),
    };
    let version = ViewerVersionRef::Number(Number::new(1.0));
    let drawn = viewer
        .saved(&scope, &artifact, &version, second_board())
        .await;
    assert!(matches!(drawn, Err(DrawError::Other(_))), "{drawn:?}");
    let asked = pages.0.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].starts_with("http://127.0.0.1:"), "{asked:?}");
    assert!(asked[0].contains("&keep=1&v=1&r="), "{asked:?}");
    assert!(asked[0].ends_with("&still=1&b=1"), "{asked:?}");
}

// runs-here: it listens on 127.0.0.1 and nothing connects.
#[tokio::test]
async fn a_picture_of_a_draft_is_taken_of_the_board_that_was_asked_for() {
    let (viewer, pages) = viewer();
    let drawn = viewer.draft(Arc::new(NoFiles), second_board()).await;
    assert!(matches!(drawn, Err(DrawError::Other(_))), "{drawn:?}");
    let asked = pages.0.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].contains("/viewer/index.html?a="), "{asked:?}");
    assert!(asked[0].ends_with("&v=1&still=1&b=1"), "{asked:?}");
}

#[tokio::test]
async fn a_picture_becomes_a_png() {
    let (viewer, _) = viewer();
    let png = viewer
        .png(&picture(2, 1), PicturePurpose::Agent)
        .await
        .unwrap();
    assert!(png.starts_with(b"\x89PNG"), "{png:?}");
}

#[tokio::test]
async fn an_answer_holds_a_small_picture_as_it_is_and_a_wide_one_smaller() {
    let (viewer, _) = viewer();
    let small = viewer
        .shown(&picture(40, 20), b"the whole one", false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(STANDARD.decode(&small.base64).unwrap(), b"the whole one");
    assert_eq!((small.width, small.height), (40, 20));

    let wide = viewer
        .shown(&picture(2500, 10), b"the whole one", false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((wide.width, wide.height), (2000, 8));
    assert!(
        STANDARD
            .decode(&wide.base64)
            .unwrap()
            .starts_with(b"\x89PNG")
    );
}

#[tokio::test]
async fn an_answer_holds_the_pictures_of_a_motion_check_side_by_side() {
    let (viewer, _) = viewer();
    assert_eq!(viewer.shown_strip(&[], false).await.unwrap(), None);
    let frames = ["before", "after"].map(|label| LabeledFrame {
        label: label.to_owned(),
        image: picture(30, 20),
        late_ms: 0,
    });
    let strip = viewer.shown_strip(&frames, false).await.unwrap().unwrap();
    assert!(strip.width >= 60, "{}", strip.width);
    assert!(
        STANDARD
            .decode(&strip.base64)
            .unwrap()
            .starts_with(b"\x89PNG")
    );
}

/// One file whose hash is what the test says it is now.
struct Hashed(Arc<Mutex<&'static str>>);

#[async_trait]
impl ServedArtifact for Hashed {
    async fn read(&self, _: Served, _: &str) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }

    async fn list(&self, _: u32) -> Result<Option<Vec<ArtifactFileHash>>> {
        Ok(Some(vec![ArtifactFileHash {
            path: "index.html".to_owned(),
            size: 3,
            hash: Some((*self.0.lock().unwrap()).to_owned()),
        }]))
    }
}

async fn digest(port: u16, token: &str) -> String {
    let request = format!(
        "GET /d/{token}/v1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    })
    .await
    .unwrap()
}

// runs-here: it listens on 127.0.0.1 and only this test connects.
#[tokio::test]
async fn a_version_whose_files_were_replaced_is_added_up_again() {
    let (viewer, _) = viewer();
    // Nothing is served yet, so there is nothing to forget and no server is started for it.
    viewer.forget_version("a", "task-1", "aaaaaaaaaaaa", 1);
    assert!(viewer.actions.servers.running().is_none());

    let server = viewer.actions.servers.get().await.unwrap();
    let hash = Arc::new(Mutex::new("first"));
    let key = artifact_server_key("a", "task-1", "aaaaaaaaaaaa");
    let token = server
        .register(&key, Arc::new(Hashed(hash.clone())))
        .unwrap();
    assert!(digest(server.port(), &token).await.contains("first"));
    *hash.lock().unwrap() = "second";
    assert!(digest(server.port(), &token).await.contains("first"));
    viewer.forget_version("a", "task-1", "aaaaaaaaaaaa", 1);
    assert!(digest(server.port(), &token).await.contains("second"));
}

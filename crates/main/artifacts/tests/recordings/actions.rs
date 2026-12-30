//! Serving an artifact and deleting parts of it, with the cases of `local-artifacts-ipc.test.ts`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_artifacts::actions::{
    ArtifactActions, ArtifactRemoval, ArtifactRemoved, ArtifactScope, OneOffFiles,
};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::outside::TaskLocks;
use kangentic_artifacts::pictures::ViewerUrl;
use kangentic_artifacts::server::ArtifactServers;
use kangentic_artifacts::store::{
    ArtifactFileInput, LocalArtifactStore, SaveOriginalInput, SaveVersionInput,
};
use kangentic_shared_types::{LocalArtifactOriginalKind, Number, Project, ProjectRemote};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::app::{FakeReports, local_artifacts};
use super::delivery::project;
use super::serve::{no_viewer, sent};
use super::support::{machine, plain_error};

const TASK: &str = "11111111-2e84-4348-85f6-a36480245a20";

/// Says whether a task is locked.
#[derive(Default)]
struct Locks(Arc<AtomicBool>);

struct Unlock(Arc<AtomicBool>);

impl Drop for Unlock {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl TaskLocks for Locks {
    fn lock(&self, task_id: &str) -> BoxFuture<'static, Box<dyn Send>> {
        assert_eq!(task_id, TASK);
        let locked = self.0.clone();
        async move {
            assert!(!locked.swap(true, Ordering::SeqCst));
            Box::new(Unlock(locked)) as Box<dyn Send>
        }
        .boxed()
    }
}

struct Rig {
    _folder: TempDir,
    actions: ArtifactActions,
    scope: ArtifactScope,
    store: LocalArtifactStore,
    locked: Arc<AtomicBool>,
    artifact_id: String,
}

impl Rig {
    /// A project whose task has one artifact with that many versions.
    async fn new(versions: u32) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let artifacts = local_artifacts(Arc::default());
        let place = artifacts.place(&folder.path().to_string_lossy()).unwrap();
        let store = artifacts.store(&place).unwrap();
        let mut artifact_id = None;
        for number in 1..=versions {
            let page = format!("<p>version {number}</p>");
            let input = SaveVersionInput {
                task_id: TASK.to_owned(),
                artifact_id: artifact_id.clone(),
                name: Some("Plan".to_owned()),
                files: vec![ArtifactFileInput::bytes("index.html", page)],
                ..SaveVersionInput::default()
            };
            artifact_id = Some(store.save_version(&input).await.unwrap().artifact.id);
        }
        let locks = Locks::default();
        let locked = locks.0.clone();
        let servers =
            ArtifactServers::new(no_viewer(), machine(), Arc::new(FakeReports::default()));
        Self {
            _folder: folder,
            actions: ArtifactActions {
                artifacts,
                servers: Arc::new(servers),
                locks: Arc::new(locks),
                machine: machine(),
            },
            scope: ArtifactScope {
                project_id: "project-1".to_owned(),
                task_id: TASK.to_owned(),
                place,
            },
            store,
            locked,
            artifact_id: artifact_id.unwrap(),
        }
    }

    async fn remove(
        &self,
        removal: ArtifactRemoval,
    ) -> (std::result::Result<ArtifactRemoved, String>, u32) {
        let ran = Mutex::new(0);
        let after = async {
            assert!(self.locked.load(Ordering::SeqCst));
            *ran.lock().unwrap() += 1;
            Ok(())
        };
        let removing =
            self.actions
                .remove_parts(&self.scope, &self.store, &self.artifact_id, removal, after);
        let removed = removing.await.map_err(|error| error.to_string());
        assert!(!self.locked.load(Ordering::SeqCst));
        let ran = *ran.lock().unwrap();
        (removed, ran)
    }

    async fn versions(&self) -> Vec<Number> {
        let artifact = self
            .store
            .get(TASK, &self.artifact_id)
            .await
            .unwrap()
            .unwrap();
        artifact
            .versions
            .iter()
            .map(|version| version.number)
            .collect()
    }
}

/// The address of a file beside the viewer page, and what the server says about it.
async fn get(url: &str, target: &str) -> (String, String) {
    let port = url.split(':').nth(2).unwrap().split('/').next().unwrap();
    let request =
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    let (head, body) = sent(port.parse().unwrap(), &request).await;
    let status = head.split(' ').nth(1).unwrap().to_owned();
    (status, String::from_utf8_lossy(&body).into_owned())
}

fn token_of(url: &str) -> &str {
    url.split_once("?a=").unwrap().1.split('&').next().unwrap()
}

// runs-here: the server listens on 127.0.0.1, and only this test asks it.
#[tokio::test]
async fn a_served_artifact_answers_until_it_is_deleted() {
    let rig = Rig::new(2).await;
    let viewer_url = rig
        .actions
        .served_viewer_url(&rig.scope, &rig.artifact_id)
        .await
        .unwrap();
    let url = viewer_url(&[("v", "2"), ("still", "1")]);
    let token = token_of(&url);
    assert!(
        url.ends_with(&format!("?a={token}&keep=1&v=2&still=1")),
        "{url}"
    );

    let file = |version: u32| format!("/a/{token}/v{version}/index.html");
    let (status, page) = get(&url, &file(2)).await;
    assert_eq!(status, "200");
    assert!(page.contains("<p>version 2</p>"), "{page}");

    // The viewer asks what a version's files add up to. The store lists them.
    let listed = rig
        .store
        .version_listing(TASK, &rig.artifact_id, Number::from(1))
        .await;
    assert_eq!(listed.unwrap()[0].path, "index.html");

    assert_eq!(get(&url, &file(1)).await.0, "200");
    let (removed, ran) = rig.remove(ArtifactRemoval::Version(Number::from(1))).await;
    assert_eq!(
        (removed, ran),
        (Ok(ArtifactRemoved::Versions(vec![Number::from(1)])), 1)
    );
    assert_eq!(get(&url, &file(1)).await.0, "404");
    assert_eq!(get(&url, &file(2)).await.0, "200");

    let (removed, ran) = rig.remove(ArtifactRemoval::Artifact).await;
    assert_eq!((removed, ran), (Ok(ArtifactRemoved::Artifact), 1));
    assert_eq!(get(&url, &file(2)).await.0, "404");
    assert_eq!(rig.store.get(TASK, &rig.artifact_id).await.unwrap(), None);
}

// runs-here: the server listens on 127.0.0.1, and only this test asks it.
#[tokio::test]
async fn a_version_on_a_host_that_is_away_has_no_digest() {
    let rig = Rig::new(1).await;
    let remote = ProjectRemote {
        host_id: "host-1".to_owned(),
        path: "/home/dev/app".to_owned(),
    };
    let project = Project {
        remote: Some(Some(remote)),
        ..project("/repos/app")
    };
    let away = ArtifactScope {
        place: rig.actions.artifacts.place_of(&project),
        ..rig.scope.clone()
    };
    let viewer_url = rig
        .actions
        .served_viewer_url(&away, &rig.artifact_id)
        .await
        .unwrap();
    let url = viewer_url(&[]);
    let token = token_of(&url);
    assert_eq!(get(&url, &format!("/d/{token}/v1")).await.0, "404");
    // The original throws for a file.
    assert_eq!(
        get(&url, &format!("/a/{token}/v1/index.html")).await.0,
        "500"
    );
}

#[tokio::test]
async fn deletes_only_versions_the_artifact_has() {
    let rig = Rig::new(3).await;
    let gone = Err("That version is gone.".to_owned());
    for removal in [ArtifactRemoval::Version, ArtifactRemoval::Before] {
        assert_eq!(
            rig.remove(removal(Number::from(9))).await,
            (gone.clone(), 0)
        );
    }
    // Nothing is before the oldest, so nothing is told.
    let nothing = (Ok(ArtifactRemoved::Versions(Vec::new())), 0);
    assert_eq!(
        rig.remove(ArtifactRemoval::Before(Number::from(1))).await,
        nothing
    );
    assert_eq!(rig.versions().await, [1.0, 2.0, 3.0]);

    let (removed, ran) = rig.remove(ArtifactRemoval::Before(Number::from(3))).await;
    let both = vec![Number::from(1), Number::from(2)];
    assert_eq!((removed, ran), (Ok(ArtifactRemoved::Versions(both)), 1));
    assert_eq!(rig.versions().await, [3.0]);

    rig.remove(ArtifactRemoval::Artifact).await.0.unwrap();
    let gone = Err("That artifact is gone.".to_owned());
    assert_eq!(
        rig.remove(ArtifactRemoval::Version(Number::from(3))).await,
        (gone, 0)
    );
}

struct Draft;

#[async_trait]
impl OneOffFiles for Draft {
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>> {
        Ok((file == "index.html").then(|| b"<p>draft</p>".to_vec()))
    }
}

// runs-here: the server listens on 127.0.0.1, and only this test asks it.
#[tokio::test]
async fn files_of_no_artifact_are_served_while_the_work_runs() {
    let rig = Rig::new(1).await;
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    for fails in [false, true] {
        let seen_by_work = seen.clone();
        let work = |viewer_url: ViewerUrl| async move {
            let url = viewer_url(&[("v", "1")]);
            let target = format!("/a/{}/v1/index.html", token_of(&url));
            let (status, page) = get(&url, &target).await;
            assert!(url.ends_with("&v=1") && !url.contains("keep"), "{url}");
            assert!(page.contains("<p>draft</p>"), "{page}");
            seen_by_work
                .lock()
                .unwrap()
                .push(json!([url, target, status]));
            if fails {
                Err(plain_error("no picture"))
            } else {
                Ok(5)
            }
        };
        let done = rig
            .actions
            .with_one_off_viewer_url(Arc::new(Draft), work)
            .await;
        assert_eq!(done.ok(), (!fails).then_some(5));
    }
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    for served in seen {
        assert_eq!(served[2], "200");
        let (url, target) = (served[0].as_str().unwrap(), served[1].as_str().unwrap());
        assert_eq!(get(url, target).await.0, "404");
    }
}

// runs-here: the server listens on 127.0.0.1, and only this test asks it.
#[tokio::test]
async fn the_server_adds_up_each_version_and_shows_an_original() {
    let rig = Rig::new(2).await;
    let viewer_url = rig
        .actions
        .served_viewer_url(&rig.scope, &rig.artifact_id)
        .await
        .unwrap();
    let url = viewer_url(&[]);
    let token = token_of(&url);
    let digest = |version: u32| format!("/d/{token}/v{version}");

    let (status, one) = get(&url, &digest(1)).await;
    assert_eq!(status, "200", "{one}");
    let (status, two) = get(&url, &digest(2)).await;
    assert_eq!(status, "200", "{two}");
    // The two pages differ, so the viewer must not take one for the other.
    assert_ne!(one, two);
    rig.remove(ArtifactRemoval::Version(Number::from(1)))
        .await
        .0
        .unwrap();
    assert_eq!(get(&url, &digest(1)).await.0, "404");

    let original = SaveOriginalInput {
        task_id: TASK.to_owned(),
        name: "Brought".to_owned(),
        kind: LocalArtifactOriginalKind::Web,
        url: None,
        files: vec![ArtifactFileInput::bytes("index.html", "<p>brought</p>")],
        readable: None,
        captured: false,
        provisional: false,
    };
    let brought = rig.store.save_original(original).await.unwrap().id;
    let viewer_url = rig
        .actions
        .served_viewer_url(&rig.scope, &brought)
        .await
        .unwrap();
    let url = viewer_url(&[]);
    let target = format!("/a/{}/original/index.html", token_of(&url));
    let (status, page) = get(&url, &target).await;
    assert_eq!(status, "200");
    assert!(page.contains("<p>brought</p>"), "{page}");
}

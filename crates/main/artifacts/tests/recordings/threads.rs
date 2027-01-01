//! The app starts the work of this crate from its commands, which may go on on another thread. A future that cannot
//! is only found where one is spawned, so this spawns each kind. It is enough that it compiles.

use std::sync::Arc;

use futures_util::future::ready;
use kangentic_artifacts::actions::{ArtifactActions, ArtifactRemoval, ArtifactScope};
use kangentic_artifacts::canvas::board_pick::{PickInput, ViewerPages, pick_board_element};
use kangentic_artifacts::delivery::notes_relay::{NotesRelay, RelayedNotes};
use kangentic_artifacts::design_kit::{
    KitCapture, KitKey, KitRecord, choose_kit_to_copy, copy_kit_into, list_kit_records,
    write_design_kit,
};
use kangentic_artifacts::files::ArtifactFs;
use kangentic_artifacts::files::source_files::{read_host_source, read_local_source};
use kangentic_artifacts::originals::brought::{
    FileTransfer, original_from_file, original_from_path,
};
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::originals::link::{LinkOriginals, LinkRequest};
use kangentic_artifacts::originals::pane::{CallerBrowser, kit_from_pane, original_from_pane};
use kangentic_artifacts::page::browser::{AgentBrowser, HiddenPages};
use kangentic_artifacts::page::live_page::{SnapshotPages, StillPages};
use kangentic_artifacts::pictures::{ArtifactPictures, PictureFor, ViewerUrl};
use kangentic_artifacts::publish::build::{PublishBuildInput, PublishBuilder};
use kangentic_artifacts::publish::publisher::{ArtifactPublisher, PublishRequest};
use kangentic_artifacts::service::{ArtifactPlace, LocalArtifacts, TaskArtifactIndex};
use kangentic_artifacts::store::{
    Content, LocalArtifactStore, SaveOriginalInput, SaveVersionInput,
};
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::files::host_transfer::HostCommandAccess;
use kangentic_shared_types::{LocalArtifact, Task, ViewerVersionRef};

fn spawned(_work: impl Future + Send) {}

#[test]
fn every_kind_of_work_can_change_threads() {
    let _ =
        |store: &LocalArtifactStore, version: &SaveVersionInput, original: SaveOriginalInput| {
            spawned(store.list(""));
            spawned(store.save_version(version));
            spawned(store.save_original(original));
            spawned(store.retake_original("", "", &[], None, false));
            spawned(store.delete_versions("", "", &[]));
            spawned(store.delete_task(""));
            spawned(store.version_files("", "", 1.into()));
            spawned(store.content_bytes("", "", Content::Original));
        };
    let _ = |artifacts: &LocalArtifacts,
             index: &Arc<dyn TaskArtifactIndex>,
             place: &ArtifactPlace,
             task: &Task| {
        spawned(artifacts.design_kit_line(None));
        spawned(artifacts.write_task_canvas_sheet(place, task));
        spawned(artifacts.remove_task_artifacts(None, ""));
        spawned(artifacts.remove_task_artifacts_on_done("", None, index, ""));
    };
    let _ = |kit: &dyn ArtifactFs, capture: &KitCapture, target: &KitKey, records: &[KitRecord]| {
        spawned(list_kit_records(kit));
        spawned(write_design_kit(kit, capture, target, 0));
        spawned(copy_kit_into(kit, "", kit, ""));
        spawned(choose_kit_to_copy(records, None, |_| ready(true)));
    };
    let _ = |actions: &ArtifactActions, scope: &ArtifactScope, store: &LocalArtifactStore| {
        spawned(actions.served_viewer_url(scope, ""));
        spawned(actions.remove_parts(scope, store, "", ArtifactRemoval::Artifact, ready(Ok(()))));
    };
    let _ = |browser: &dyn CallerBrowser, viewers: &dyn ViewerPages, input: &PickInput| {
        spawned(kit_from_pane(browser, &[]));
        spawned(original_from_pane(browser));
        spawned(pick_board_element(viewers, 1, input));
    };
    let _ =
        |browser: AgentBrowser| spawned(async move { original_from_pane(&browser).await.is_ok() });
    let _ = |pages: Arc<HiddenPages>| -> (Arc<dyn StillPages>, Arc<dyn SnapshotPages>) {
        (pages.clone(), pages)
    };
    let _ = |links: &LinkOriginals, link: &LinkRequest| spawned(links.original_from_link(link));
    let _ = |conversions: &FileConversions, disk: &Arc<dyn Disk>, transfer: FileTransfer| {
        spawned(original_from_file(conversions, None, None));
        spawned(original_from_path(conversions, disk, None, None, transfer));
        spawned(read_local_source(disk, conversions, ""));
    };
    let _ = |access: &dyn HostCommandAccess, conversions: &FileConversions| {
        spawned(read_host_source(access, conversions, ""));
    };
    let _ = |pictures: &Arc<ArtifactPictures>,
             artifact: &LocalArtifact,
             url: ViewerUrl,
             version: &ViewerVersionRef| {
        spawned(pictures.draft_picture(&url, 0, None, None));
        spawned(pictures.picture(
            artifact,
            ready(Ok(url.clone())),
            version,
            0,
            PictureFor::Agent,
            None,
            None,
        ));
        spawned(pictures.still("", artifact, ready(Ok(url)), None));
    };
    let _ = |builder: &PublishBuilder, input: &PublishBuildInput<'_>, url: ViewerUrl| {
        spawned(builder.build(input, ready(Ok(url))));
    };
    let _ = |publisher: &Arc<ArtifactPublisher>, request: PublishRequest| {
        spawned(publisher.publish(request))
    };
    let _ = |relay: &NotesRelay, task: &Task, notes: RelayedNotes| {
        spawned(relay.relay("", task, notes))
    };
}

//! The checks: a page to picture, a page to copy, and the files of a page.

use std::pin::Pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use kangentic_artifacts::canvas::board_pick::{PickInput, ViewerPages, pick_board_element};
use kangentic_artifacts::page::browser::HiddenPages;
use kangentic_artifacts::page::live_page::{
    FileAnswer, PageFiles, PageFrame, SnapshotPage, SnapshotPages, SnapshotRequest, StillPage,
    StillPages,
};
use kangentic_artifacts::pictures::picture_size::{PictureCrop, PictureSize};
use kangentic_browser_cdp::{CpuSpeedLimit, HostGapMark, Machine, ShotFolder};
use kangentic_browser_sessions::cookies::jar_seeder::JarSeeder;
use kangentic_browser_sessions::drive::agent_input::AgentInputSignal;
use kangentic_browser_sessions::drive::drive_queue::GuestDriveQueues;
use kangentic_browser_sessions::drive::passkeys::{PasskeyGuard, PasskeyGuardParts};
use kangentic_browser_sessions::host::outside::{HandledFailure, Reports};
use kangentic_browser_sessions::lanes::{LaneManager, LaneManagerParts};
use kangentic_browser_sessions::pane::pane_pages::PaneHiddenPages;
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_browser_sessions::registry::guest_stores::{
    GuestCrashes, GuestId, ThrottleOwners, ViewportOverrides,
};
use kangentic_browser_sessions::registry::guests::Guests;
use serde_json::{Value, json};
use tokio::runtime::Handle;

use crate::pages::{LARGE, SENT};
use crate::rig::{Outcome, Rig, pause, within};

pub async fn run(rig: &Rig) -> Outcome {
    let pages = HiddenPages::new(Arc::new(lanes(rig)));
    let size = PictureSize {
        width: 800.0,
        height: 600.0,
    };
    let slot = Mutex::new(Ok(()));
    let done = |outcome: Outcome| *slot.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    let take = || {
        std::mem::replace(
            &mut *slot.lock().unwrap_or_else(PoisonError::into_inner),
            Ok(()),
        )
    };

    let work = Box::new(|page: Arc<dyn StillPage>| {
        Box::pin(async move { done(still(rig, &*page).await) })
            as Pin<Box<dyn Future<Output = ()> + Send>>
    });
    pages
        .with_still_page(&rig.pages.at("/still"), size, work)
        .await?;
    take()?;

    let request = SnapshotRequest {
        project_id: "p1".to_owned(),
        owner_key: "t1".to_owned(),
        url: rig.pages.at("/signed"),
    };
    let work = Box::new(|page: Arc<dyn SnapshotPage>| {
        Box::pin(async move { done(snapshot(rig, &*page).await) })
            as Pin<Box<dyn Future<Output = ()> + Send>>
    });
    pages.with_snapshot_page(request, work).await?;
    take()?;

    let work = Box::new(|page: Arc<dyn StillPage>| {
        Box::pin(async move { done(busy(rig, &*page).await) })
            as Pin<Box<dyn Future<Output = ()> + Send>>
    });
    pages
        .with_still_page(&rig.pages.at("/with-busy"), size, work)
        .await?;
    take()
}

fn lanes(rig: &Rig) -> LaneManager {
    let runtime = Handle::current();
    let reports: Arc<dyn Reports> = Arc::new(Quiet);
    let guests = Arc::new(Guests::new(Arc::new(Computer), runtime.clone()));
    let input = Arc::new(AgentInputSignal::new(runtime.clone()));
    let passkeys = PasskeyGuard::new(PasskeyGuardParts {
        input: Arc::clone(&input),
        queues: Arc::new(GuestDriveQueues::new(runtime.clone())),
        throttles: Arc::default(),
        sizes: Arc::default(),
        reports: Arc::clone(&reports),
    });
    LaneManager::new(LaneManagerParts {
        windows: Arc::new(PaneHiddenPages::new(Arc::clone(&rig.sessions), rig.host())),
        registry: Arc::new(PaneRegistry::new(
            Arc::clone(&guests),
            Arc::new(ViewportOverrides::default()),
            Arc::new(ThrottleOwners::default()),
            Arc::clone(&reports),
        )),
        seeder: Arc::new(JarSeeder::new(
            Arc::new(rig.jars()),
            Arc::new(Computer),
            runtime.clone(),
        )),
        passkeys: Arc::new(passkeys),
        crashes: Arc::new(GuestCrashes::default()),
        guests,
        input,
        reports,
        runtime,
    })
}

/// Each frame below one, with the frames in it after it.
async fn frames_below(frame: &dyn PageFrame) -> Outcome<Vec<Arc<dyn PageFrame>>> {
    let mut found = Vec::new();
    let mut open = within(frame.children()).await??;
    open.reverse();
    while let Some(frame) = open.pop() {
        let mut inner = within(frame.children()).await??;
        inner.reverse();
        open.extend(inner);
        found.push(frame);
    }
    Ok(found)
}

fn addresses(frames: &[Arc<dyn PageFrame>]) -> Vec<String> {
    frames.iter().map(|frame| frame.url().to_owned()).collect()
}

/// Every frame's own answer.
async fn titles(frames: &[Arc<dyn PageFrame>]) -> Vec<Value> {
    let mut titles = Vec::new();
    for frame in frames {
        let asked = within(frame.evaluate("Promise.resolve(document.title)")).await;
        titles.push(match asked {
            Ok(Ok(title)) => title,
            Ok(Err(error)) => json!(format!("refused: {error}")),
            Err(_) => json!("no answer"),
        });
    }
    titles
}

async fn still(rig: &Rig, page: &dyn StillPage) -> Outcome {
    let main = page.main_frame();
    let frames = frames_below(&*main).await?;
    let is = addresses(&frames);
    let wanted = [
        rig.pages.at("/sandboxed#part-1"),
        rig.pages.at("/near#part-2"),
        "about:srcdoc".to_owned(),
        rig.pages.at("/in-shadow"),
        rig.pages.elsewhere("/far"),
        rig.pages.elsewhere("/nested"),
    ];
    rig.check(
        "the frames come in the page's order, with their parts",
        is == wanted,
        is,
    );
    let is = titles(&frames).await;
    let wanted = ["sandboxed", "near", "inner", "in-shadow", "far", "nested"];
    rig.check("a script runs in its own frame", is == wanted, is);
    let again = frames_below(&*main).await?;
    let ids = |frames: &[Arc<dyn PageFrame>]| -> Vec<String> {
        frames.iter().map(|frame| frame.id().to_owned()).collect()
    };
    rig.check(
        "a frame keeps its id",
        ids(&frames) == ids(&again),
        ids(&again),
    );

    for (kind, frame) in [
        ("page", &main),
        ("frame of its own", &frames[0]),
        ("frame inside", &frames[1]),
    ] {
        let nothing = within(frame.evaluate("undefined")).await??;
        let thrown = within(frame.evaluate("(() => { throw new TypeError('no') })()")).await?;
        let thrown = thrown
            .err()
            .map(|error| error.to_string())
            .unwrap_or_default();
        let is_right = nothing.is_null() && thrown.starts_with("TypeError: no");
        rig.check(
            &format!("no value is null, and an error is an error: {kind}"),
            is_right,
            thrown,
        );
    }

    let title = page.title().await;
    rig.check("the title is the page's", title == "still", title);
    let began = Instant::now();
    let whole = within(page.capture(None)).await??;
    let is = (
        whole.width,
        whole.height,
        whole
            .rgba
            .chunks_exact(4)
            .nth(590 * 800 + 700)
            .map(<[u8]>::to_vec),
    );
    rig.check(
        "a picture is as large as the page",
        is == (800, 600, Some(vec![255, 0, 0, 255])),
        (is, began.elapsed()),
    );
    within(main.evaluate("scrollTo(0, 900)")).await??;
    let part = PictureCrop {
        x: 10.0,
        y: 110.0,
        width: 50.0,
        height: 40.0,
    };
    let part = within(page.capture(Some(part))).await??;
    let is_green = part
        .rgba
        .chunks_exact(4)
        .all(|pixel| pixel == [0, 255, 0, 255]);
    let is = (part.width, part.height, is_green);
    rig.check(
        "a part is taken of what is in view",
        is == (50, 40, true),
        is,
    );

    page.resize(PictureSize {
        width: 390.0,
        height: 3000.0,
    });
    pause(300).await;
    let whole = within(page.capture(None)).await??;
    let is = (whole.width, whole.height);
    rig.check("a tall page is drawn whole", is == (390, 3000), is);
    Ok(())
}

async fn snapshot(rig: &Rig, page: &dyn SnapshotPage) -> Outcome {
    let main = page.main_frame();
    let frames = frames_below(&*main).await?;
    // The driver has had the time to let go of them.
    pause(500).await;
    let is = (addresses(&frames), titles(&frames).await);
    let wanted = [rig.pages.elsewhere("/far"), rig.pages.elsewhere("/nested")];
    rig.check(
        "the frames of a page with sign-ins stay",
        is.0 == wanted && is.1 == ["far", "nested"],
        is,
    );
    within(main.evaluate("document.body.append(document.createElement('iframe'))")).await??;
    within(main.evaluate("void (document.querySelectorAll('iframe')[1].src = '/late')")).await??;
    pause(500).await;
    let is = addresses(&frames_below(&*main).await?);
    rig.check(
        "a new frame is found",
        is.last() == Some(&rig.pages.at("/late")),
        is,
    );

    let files = page.files();
    let (answer, bytes) = fetched(&*files, &rig.pages.elsewhere("/plain.bin")).await?;
    let is = (answer.ok, bytes.starts_with(b"<!doctype html>"));
    rig.check("a file of another site is read", is == (true, true), is);
    let (answer, bytes) = fetched(&*files, &rig.pages.at("/private.txt")).await?;
    let is = (answer.ok, answer.content_type, String::from_utf8(bytes)?);
    let wanted = (true, Some("text/plain".to_owned()), "for you".to_owned());
    rig.check(
        "a file is asked for with the page's sign-in",
        is == wanted,
        is,
    );
    let answer = within(files.fetch(&rig.pages.at("/missing.png"))).await??;
    let is = (
        answer.ok,
        answer.content_type.clone(),
        answer.content_length.clone(),
    );
    let wanted = (false, Some("image/png".to_owned()), Some("7".to_owned()));
    rig.check("a file that is not there says so", is == wanted, is);
    let nobody = within(files.fetch("http://127.0.0.1:9/file")).await?;
    let is = nobody.err().map(|error| error.to_string());
    rig.check("a site that does not answer is an error", is.is_some(), is);
    let (answer, bytes) = fetched(&*files, &rig.pages.at("/large.bin")).await?;
    let is = (bytes.len(), answer.content_length);
    rig.check(
        "a large file comes whole",
        is == (LARGE, Some(LARGE.to_string())),
        is,
    );

    let mut answer = within(files.fetch(&rig.pages.at("/large.bin"))).await??;
    let first = within(answer.body.next())
        .await??
        .map_or(0, |bytes| bytes.len());
    drop(answer);
    let (answer, _) = fetched(&*files, &rig.pages.at("/private.txt")).await?;
    rig.check(
        "a file that is let go of holds nothing up",
        first > 0 && answer.ok,
        first,
    );

    let endless = rig.pages.at("/endless.bin");
    let given_up = tokio::time::timeout(Duration::from_millis(700), files.fetch(&endless)).await;
    pause(2000).await;
    let sent = SENT.load(Ordering::SeqCst);
    // Said and not checked: the original ends the download, and the browser here offers no way to.
    println!(
        "noted   a download that was given up on: {} bytes went out, {}",
        sent,
        given_up.is_err()
    );
    Ok(())
}

async fn fetched(files: &dyn PageFiles, address: &str) -> Outcome<(FileAnswer, Vec<u8>)> {
    let mut answer = within(files.fetch(address)).await??;
    let mut bytes = Vec::new();
    while let Some(part) = within(answer.body.next()).await?? {
        bytes.extend(part);
    }
    Ok((answer, bytes))
}

async fn busy(rig: &Rig, page: &dyn StillPage) -> Outcome {
    pause(1000).await;
    let began = Instant::now();
    let frames = within(page.main_frame().children()).await??;
    let is = addresses(&frames);
    rig.check(
        "a frame that never answers is still found",
        is == [rig.pages.at("/busy")] && began.elapsed() < Duration::from_secs(3),
        (is, began.elapsed()),
    );
    let window = OneWindow(page.main_frame());
    let elsewhere = PickInput {
        page_id: 1.into(),
        frame_url: rig.pages.at("/gone").into(),
        x: 1.into(),
        y: 1.into(),
        ..PickInput::default()
    };
    let began = Instant::now();
    let picked = pick_board_element(&window, 1, &elsewhere).await?;
    rig.check(
        "and ends no search that goes through it",
        picked.is_none() && began.elapsed() < Duration::from_secs(3),
        began.elapsed(),
    );
    let asked = tokio::time::timeout(Duration::from_secs(1), frames[0].evaluate("1")).await;
    let title = page.title().await;
    rig.check(
        "and holds only its own answer up",
        asked.is_err() && title == "with busy",
        title,
    );
    Ok(())
}

struct OneWindow(Arc<dyn PageFrame>);

impl ViewerPages for OneWindow {
    fn shown_in(&self, _window_id: u32, _page_id: i64) -> Option<Arc<dyn PageFrame>> {
        Some(Arc::clone(&self.0))
    }
}

struct Quiet;

impl Reports for Quiet {
    fn failure(&self, failure: HandledFailure) {
        println!("reported  {}", failure.name);
    }
    fn event(&self, _name: &'static str, _props: &[(&'static str, &'static str)]) {}
    fn browser_pane_used(&self) {}
    fn mark_browser_guest(&self, _guest: GuestId) {}
    fn mark_artifact_viewer(&self, _guest: GuestId) {}
}

struct Computer;

impl Machine for Computer {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
    fn cpu_speed_limit(&self) -> CpuSpeedLimit {
        CpuSpeedLimit::Unknown
    }
    fn host_gap_mark(&self) -> HostGapMark {
        HostGapMark(Arc::new(()))
    }
    fn shot_folder(&self) -> Option<ShotFolder> {
        None
    }
}

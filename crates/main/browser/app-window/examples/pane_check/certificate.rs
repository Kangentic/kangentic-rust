//! What happens when a server wants a client certificate and exactly one fits: Chromium's own box, answered with real
//! keys. `scripts/port-chromium/certificate.py` has the server and makes the certificate up. It wants a HOME of its
//! own, which `scripts/port-chromium/check.sh` gives.
//!
//! The word after the mode is a folder for pictures of the screen.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use kangentic_browser_pane::{PermissionKind, Place, Rect, WindowHandle};
use serde_json::json;

use crate::desktop::{click_at, close_second_window, open_second_window, picture, press_in};
use crate::rig::{LIMIT, Outcome, Rig, Tab, Watcher, lock, pause, timed, until};

/// The names of these keys on a keyboard, as its hardware counts them.
const ESCAPE: isize = 1;
const ENTER: isize = 28;

/// Ends when its input closes, which is when this goes.
struct Server {
    _program: Child,
    address: String,
}

impl Server {
    fn start() -> Outcome<Self> {
        let mut program = Command::new("python3")
            .arg("scripts/port-chromium/certificate.py")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = program.stdout.take().ok_or("the server has no output")?;
        let mut address = String::new();
        BufReader::new(output).read_line(&mut address)?;
        if address.is_empty() {
            return Err("the server did not start".into());
        }
        Ok(Self {
            _program: program,
            address: address.trim().to_owned(),
        })
    }
}

fn picture_of_screen(name: &str) -> Outcome {
    let folder = std::env::args()
        .nth(2)
        .ok_or("name a folder for pictures")?;
    let file = PathBuf::from(folder).join(name);
    let status = Command::new("import")
        .args(["-window", "root"])
        .arg(file)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err("no picture of the screen".into())
    }
}

const PLACE: Rect = Rect::new(20, 60, 600, 400);

/// A pane of a profile that has not been to the server.
async fn new_visitor(rig: &Rig, profile: &str, may_ask: bool) -> Outcome<Tab> {
    let client = Watcher {
        allows_permissions: may_ask,
        ..Watcher::default()
    };
    let tab = rig.create_with(profile, PLACE, client).await?;
    // The server's own certificate is made up as well.
    tab.send(None, "Security.enable", json!({})).await?;
    let ignore = json!({"ignore": true});
    tab.send(None, "Security.setIgnoreCertificateErrors", ignore)
        .await?;
    Ok(tab)
}

fn asked_for_box(tab: &Tab) -> usize {
    lock(&tab.client.permissions)
        .iter()
        .filter(|request| request.kind == PermissionKind::CertificateBox)
        .count()
}

/// Chromium draws the box into the page's own window. It is of a light grey that no page here has.
fn shows_box(rig: &Rig, window: WindowHandle) -> Outcome<bool> {
    let seen = picture(&rig.window, window)?;
    let mut grey = 0;
    for x in (PLACE.x..PLACE.x + PLACE.width).step_by(10) {
        for y in (PLACE.y..PLACE.y + PLACE.height).step_by(10) {
            let is_grey = seen.at(x, y).iter().all(|part| (235..=250).contains(part));
            grey += i32::from(is_grey);
        }
    }
    // Of 2400 places.
    Ok(grey > 200)
}

async fn box_is(rig: &Rig, is_there: bool) -> bool {
    box_in(rig, rig.top, is_there).await
}

async fn box_in(rig: &Rig, window: WindowHandle, is_there: bool) -> bool {
    let look = || (shows_box(rig, window).ok()? == is_there).then_some(());
    until(LIMIT / 2, look).await.is_some()
}

/// Go to the server, and wait for the box.
async fn open_box(rig: &Rig, tab: &Tab, server: &Server) -> Outcome {
    tab.pane.navigate(&server.address).await?;
    if !box_is(rig, true).await {
        return Err("no box came".into());
    }
    // Chromium takes no click in a box that has only just come.
    pause(1500).await;
    Ok(())
}

pub async fn run(rig: &Rig) -> Outcome {
    let server = Server::start()?;
    let beside = rig
        .open("kng-beside", Rect::new(640, 60, 200, 200), "/green")
        .await?;
    for (key, name, expected) in [
        (ESCAPE, "escape", "no certificate"),
        (ENTER, "enter", "Made-up user"),
    ] {
        let tab = new_visitor(rig, &format!("kng-{name}"), true).await?;
        let from = tab.client.heard();
        open_box(rig, &tab, &server).await?;
        picture_of_screen(&format!("{name}.png"))?;
        rig.check(
            "a box shows, and the page waits for its answer",
            asked_for_box(&tab) == 1 && tab.pane.state().is_loading,
            format!("{:?}", tab.pane.state()),
        );
        // On its title, which gives it the keyboard.
        click_at(rig.top, PLACE.x + PLACE.width / 2, PLACE.y + 68)?;
        pause(300).await;
        press_in(0, 0, key);
        let loaded = tab.loaded(from, LIMIT).await;
        let title = tab.eval("document.title").await?;
        rig.check(
            &format!("{name} in the box gives the server: {expected}"),
            loaded.is_ok() && title == expected && box_is(rig, false).await,
            format!("{loaded:?} {title}"),
        );
        tab.pane.close().await?;
    }

    let tab = new_visitor(rig, "kng-alone", false).await?;
    let loaded = tab.go(&server.address).await;
    let title = tab.eval("document.title").await?;
    picture_of_screen("alone.png")?;
    rig.check(
        "no box shows where nobody is there, and the server gets none",
        loaded.is_ok()
            && title == "no certificate"
            && asked_for_box(&tab) == 1
            && !shows_box(rig, rig.top)?,
        format!("{loaded:?} {title}"),
    );
    tab.pane.close().await?;

    leaves_with_a_box(rig, &server, &beside).await?;
    its_window_goes_with_a_box(rig, &server, &beside).await?;

    let tab = new_visitor(rig, "kng-last", true).await?;
    open_box(rig, &tab, &server).await?;
    let (ended, milliseconds) = timed(tokio::time::timeout(LIMIT, rig.panes.shut_down())).await;
    rig.check(
        "the browser ends with a box open",
        matches!(ended, Ok(Ok(()))) && milliseconds < 4000.0,
        format!("{ended:?} in {milliseconds:.0} ms"),
    );
    Ok(())
}

/// The user goes on without an answer to the box. Every other page stays.
async fn leaves_with_a_box(rig: &Rig, server: &Server, beside: &Tab) -> Outcome {
    let tab = new_visitor(rig, "kng-elsewhere", true).await?;
    open_box(rig, &tab, server).await?;
    let elsewhere = rig.pages.here("/blue");
    // The page that waited for the box ends as canceled first, so this waits for the state.
    tab.pane.navigate(&elsewhere).await?;
    let is_there = || {
        let state = tab.pane.state();
        (state.url == elsewhere && !state.is_loading).then_some(())
    };
    let is_there = until(LIMIT, is_there).await.is_some();
    let is_gone = box_is(rig, false).await;
    rig.check(
        "a page that goes elsewhere takes its box along",
        is_there && is_gone,
        format!("{:?}, box gone {is_gone}", tab.pane.state()),
    );
    tab.pane.close().await?;

    for turn in 1..=3 {
        let tab = new_visitor(rig, &format!("kng-closed-{turn}"), true).await?;
        open_box(rig, &tab, server).await?;
        let closed = tab.pane.close().await;
        let is_gone = box_is(rig, false).await;
        pause(2500).await;
        let answer = beside.eval("document.title").await;
        rig.check(
            "a pane closes with its box open, and the one beside it stays",
            closed.is_ok() && is_gone && matches!(&answer, Ok(title) if title == "green"),
            format!("{closed:?}, box gone {is_gone}, {answer:?}"),
        );
    }
    Ok(())
}

/// As a popup closes: its page goes to the main window, out of sight, then its window goes, and then the page closes. The
/// check of the browser's end after this one fails when the page does not go there first.
async fn its_window_goes_with_a_box(rig: &Rig, server: &Server, beside: &Tab) -> Outcome {
    for turn in 1..=3 {
        let own = open_second_window(&rig.window, Rect::new(900, 500, 640, 480))?;
        let tab = new_visitor(rig, &format!("kng-window-{turn}"), true).await?;
        let place = |window, is_shown| Place {
            window,
            bounds: PLACE,
            is_shown,
        };
        tab.pane.move_to(place(own, true)).await?;
        tab.pane.navigate(&server.address).await?;
        let has_box = box_in(rig, own, true).await;
        pause(1500).await;
        picture_of_screen(&format!("window-{turn}.png"))?;
        let moved = tab.pane.move_to(place(rig.top, false)).await;
        close_second_window(&rig.window, own)?;
        pause(500).await;
        let closed = tab.pane.close().await;
        pause(2500).await;
        let answer = beside.eval("document.title").await;
        rig.check(
            "a window goes while its page has a box open, and every other page stays",
            has_box
                && moved.is_ok()
                && closed.is_ok()
                && matches!(&answer, Ok(title) if title == "green"),
            format!("box {has_box}, {moved:?}, {closed:?}, {answer:?}"),
        );
    }
    Ok(())
}
